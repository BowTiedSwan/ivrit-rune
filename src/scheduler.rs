//! Scheduling for Ivrit Rune.
//!
//! This is a deliberately small, well-defined scheduler: SM-2 style ease
//! factors for graduated review cards, plus intraday learning and relearning
//! steps for new/lapsed cards.  It is **not** FSRS and it is not a clone of
//! Anki's scheduler.  The exact rules below are the contract:
//!
//! * New cards are available immediately.  Learning steps are 1 minute and
//!   10 minutes.  Hard repeats the current step after 6/15 minutes, Again goes
//!   back to the first step, Good advances, Easy graduates at 4 days.
//! * Graduating with Good gives a 1 day interval.
//! * Graduated cards use SM-2 ease (starts at 2.5, floor 1.3):
//!   - Again: ease -0.20, interval halved (min 1 day), enter 10 minute
//!     relearning.
//!   - Hard: ease -0.15, interval * 1.2.
//!   - Good: interval * ease.
//!   - Easy: ease +0.15, interval * ease * 1.3.
//! * Relearning: Again/Hard repeat after 10 minutes; Good returns to review at
//!   the reduced interval; Easy returns to review at max(2, interval * 1.5)
//!   days and adds the usual Easy ease bonus.
//! * Intervals are capped at 36,500 days.
//!
//! Due timestamps are Unix seconds.  All arithmetic is done from the supplied
//! `now`, never from a hidden wall clock, which makes previews and tests
//! deterministic.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub const EASE_DEFAULT: f64 = 2.5;
pub const EASE_MIN: f64 = 1.3;
pub const EASE_MAX: f64 = 5.0;
pub const MAX_INTERVAL_DAYS: f64 = 36_500.0;
pub const LEARNING_STEPS_MINUTES: [i64; 2] = [1, 10];
pub const HARD_LEARNING_MINUTES: [i64; 2] = [6, 15];
pub const RELEARNING_MINUTES: i64 = 10;
pub const GRADUATING_INTERVAL_DAYS: f64 = 1.0;
pub const EASY_GRADUATING_INTERVAL_DAYS: f64 = 4.0;
pub const HARD_MULTIPLIER: f64 = 1.2;
pub const EASY_MULTIPLIER: f64 = 1.3;
pub const AGAIN_EASE_PENALTY: f64 = 0.20;
pub const HARD_EASE_PENALTY: f64 = 0.15;
pub const EASY_EASE_BONUS: f64 = 0.15;
pub const SECONDS_PER_DAY: i64 = 86_400;

/// The four answers a learner can give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    pub const ALL: [Rating; 4] = [Rating::Again, Rating::Hard, Rating::Good, Rating::Easy];

    /// Stable database/log representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Rating::Again => "again",
            Rating::Hard => "hard",
            Rating::Good => "good",
            Rating::Easy => "easy",
        }
    }

    /// Index used by UI code that wants the same order as `preview_intervals`.
    pub fn index(self) -> usize {
        match self {
            Rating::Again => 0,
            Rating::Hard => 1,
            Rating::Good => 2,
            Rating::Easy => 3,
        }
    }
}

impl fmt::Display for Rating {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Rating {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "again" | "0" => Ok(Rating::Again),
            "hard" | "1" => Ok(Rating::Hard),
            "good" | "2" => Ok(Rating::Good),
            "easy" | "3" => Ok(Rating::Easy),
            other => Err(format!("unknown rating: {other}")),
        }
    }
}

/// Persisted card phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardState {
    New,
    Learning,
    Review,
    Relearning,
}

impl CardState {
    pub fn as_str(self) -> &'static str {
        match self {
            CardState::New => "new",
            CardState::Learning => "learning",
            CardState::Review => "review",
            CardState::Relearning => "relearning",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "learning" => CardState::Learning,
            "review" => CardState::Review,
            "relearning" => CardState::Relearning,
            _ => CardState::New,
        }
    }
}

impl fmt::Display for CardState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Complete scheduler state for one card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SrsState {
    pub state: CardState,
    pub learning_step: i64,
    /// Unix seconds at which the card becomes due.
    pub due: i64,
    pub interval_days: f64,
    pub ease: f64,
    pub reps: i64,
    pub lapses: i64,
    pub last_review: Option<i64>,
}

impl SrsState {
    /// State assigned to a freshly created card.  It is due immediately.
    pub fn initial(now: i64) -> Self {
        Self {
            state: CardState::New,
            learning_step: 0,
            due: now,
            interval_days: 0.0,
            ease: EASE_DEFAULT,
            reps: 0,
            lapses: 0,
            last_review: None,
        }
    }
}

fn clamp_ease(ease: f64) -> f64 {
    ease.clamp(EASE_MIN, EASE_MAX)
}

fn clamp_interval(days: f64) -> f64 {
    (days.clamp(1.0, MAX_INTERVAL_DAYS) * 10_000.0).round() / 10_000.0
}

fn round_interval(days: f64) -> f64 {
    (days * 10_000.0).round() / 10_000.0
}

fn days_to_due(now: i64, days: f64) -> i64 {
    now.saturating_add((round_interval(days) * SECONDS_PER_DAY as f64).round() as i64)
}

fn minutes_to_due(now: i64, minutes: i64) -> i64 {
    now.saturating_add(minutes.saturating_mul(60))
}

fn graduate(mut state: SrsState, now: i64, days: f64, ease_bonus: f64) -> SrsState {
    state.state = CardState::Review;
    state.learning_step = 0;
    state.interval_days = clamp_interval(days);
    state.ease = clamp_ease(state.ease + ease_bonus);
    state.due = days_to_due(now, state.interval_days);
    state
}

fn review_learning(mut state: SrsState, rating: Rating, now: i64) -> SrsState {
    let step = state.learning_step.clamp(0, (LEARNING_STEPS_MINUTES.len() - 1) as i64);

    match rating {
        Rating::Again => {
            state.state = CardState::Learning;
            state.learning_step = 0;
            state.due = minutes_to_due(now, LEARNING_STEPS_MINUTES[0]);
        }
        Rating::Hard => {
            state.state = CardState::Learning;
            state.learning_step = step;
            let delay = HARD_LEARNING_MINUTES
                .get(step as usize)
                .copied()
                .unwrap_or(HARD_LEARNING_MINUTES[HARD_LEARNING_MINUTES.len() - 1]);
            state.due = minutes_to_due(now, delay);
        }
        Rating::Good => {
            let next = step + 1;
            if next >= LEARNING_STEPS_MINUTES.len() as i64 {
                state = graduate(state, now, GRADUATING_INTERVAL_DAYS, 0.0);
            } else {
                state.state = CardState::Learning;
                state.learning_step = next;
                state.due = minutes_to_due(now, LEARNING_STEPS_MINUTES[next as usize]);
            }
        }
        Rating::Easy => {
            state = graduate(state, now, EASY_GRADUATING_INTERVAL_DAYS, EASY_EASE_BONUS);
        }
    }

    state
}

fn review_graduated(mut state: SrsState, rating: Rating, now: i64) -> SrsState {
    match rating {
        Rating::Again => {
            state.lapses = state.lapses.saturating_add(1);
            state.ease = clamp_ease(state.ease - AGAIN_EASE_PENALTY);
            state.interval_days = clamp_interval(state.interval_days * 0.5);
            state.state = CardState::Relearning;
            state.learning_step = 0;
            state.due = minutes_to_due(now, RELEARNING_MINUTES);
        }
        Rating::Hard => {
            state.ease = clamp_ease(state.ease - HARD_EASE_PENALTY);
            state.interval_days = clamp_interval(state.interval_days * HARD_MULTIPLIER);
            state.state = CardState::Review;
            state.learning_step = 0;
            state.due = days_to_due(now, state.interval_days);
        }
        Rating::Good => {
            state.interval_days = clamp_interval(state.interval_days * state.ease);
            state.state = CardState::Review;
            state.learning_step = 0;
            state.due = days_to_due(now, state.interval_days);
        }
        Rating::Easy => {
            let previous_ease = state.ease;
            state.ease = clamp_ease(state.ease + EASY_EASE_BONUS);
            state.interval_days = clamp_interval(state.interval_days * previous_ease * EASY_MULTIPLIER);
            state.state = CardState::Review;
            state.learning_step = 0;
            state.due = days_to_due(now, state.interval_days);
        }
    }

    state
}

fn review_relearning(mut state: SrsState, rating: Rating, now: i64) -> SrsState {
    match rating {
        Rating::Again => {
            state.state = CardState::Relearning;
            state.learning_step = 0;
            state.due = minutes_to_due(now, RELEARNING_MINUTES);
        }
        Rating::Hard => {
            state.state = CardState::Relearning;
            state.learning_step = 0;
            state.due = minutes_to_due(now, RELEARNING_MINUTES);
        }
        Rating::Good => {
            state.state = CardState::Review;
            state.learning_step = 0;
            state.interval_days = clamp_interval(state.interval_days);
            state.due = days_to_due(now, state.interval_days);
        }
        Rating::Easy => {
            state.ease = clamp_ease(state.ease + EASY_EASE_BONUS);
            state.state = CardState::Review;
            state.learning_step = 0;
            state.interval_days = clamp_interval((state.interval_days * 1.5).max(2.0));
            state.due = days_to_due(now, state.interval_days);
        }
    }

    state
}

/// Compute the next state without mutating the input.  Reps and last_review
/// are advanced here so callers can persist the result verbatim.
pub fn review(current: &SrsState, rating: Rating, now: i64) -> SrsState {
    let mut state = current.clone();
    state.reps = state.reps.saturating_add(1);
    state.last_review = Some(now);
    state.ease = clamp_ease(state.ease);

    let next = match state.state {
        CardState::New | CardState::Learning => review_learning(state, rating, now),
        CardState::Review => review_graduated(state, rating, now),
        CardState::Relearning => review_relearning(state, rating, now),
    };

    // A card must never come back before "now"; guards against odd imported
    // state values while keeping the supplied clock authoritative.
    let mut next = next;
    if next.due < now {
        next.due = now;
    }
    next
}

/// Convenience for UI labels: the four due offsets (seconds) that would result
/// from each rating, in Again/Hard/Good/Easy order.
pub fn preview(current: &SrsState, now: i64) -> [i64; 4] {
    let mut out = [0i64; 4];
    for rating in Rating::ALL {
        let next = review(current, rating, now);
        out[rating.index()] = next.due.saturating_sub(now).max(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_card_preview_is_stable() {
        let now = 1_700_000_000;
        let state = SrsState::initial(now);
        assert_eq!(preview(&state, now), [60, 360, 600, 345_600]);
    }

    #[test]
    fn learning_advances_then_graduates() {
        let now = 1_700_000_000;
        let state = SrsState::initial(now);

        let state = review(&state, Rating::Good, now);
        assert_eq!(state.state, CardState::Learning);
        assert_eq!(state.learning_step, 1);
        assert_eq!(state.due, now + 600);

        let state = review(&state, Rating::Good, now + 600);
        assert_eq!(state.state, CardState::Review);
        assert_eq!(state.interval_days, 1.0);
        assert_eq!(state.due, now + 600 + SECONDS_PER_DAY);
        assert_eq!(state.reps, 2);
    }

    #[test]
    fn graduated_intervals_follow_sm2() {
        let now = 1_700_000_000;
        let mut state = SrsState::initial(now);
        state.state = CardState::Review;
        state.learning_step = 0;
        state.interval_days = 3.0;
        state.ease = 2.5;
        state.reps = 5;

        let good = review(&state, Rating::Good, now);
        assert_eq!(good.interval_days, 7.5);
        assert_eq!(good.due, now + (7.5 * SECONDS_PER_DAY as f64) as i64);

        let hard = review(&state, Rating::Hard, now);
        assert_eq!(hard.interval_days, 3.6);
        assert!((hard.ease - 2.35).abs() < 1e-9);

        let easy = review(&state, Rating::Easy, now);
        assert_eq!(easy.interval_days, 9.75);
        assert!((easy.ease - 2.65).abs() < 1e-9);
    }

    #[test]
    fn again_enters_relearning_and_reduces_interval() {
        let now = 1_700_000_000;
        let mut state = SrsState::initial(now);
        state.state = CardState::Review;
        state.interval_days = 10.0;
        state.ease = 2.5;
        state.reps = 8;

        let lapsed = review(&state, Rating::Again, now);
        assert_eq!(lapsed.state, CardState::Relearning);
        assert_eq!(lapsed.lapses, 1);
        assert_eq!(lapsed.interval_days, 5.0);
        assert_eq!(lapsed.due, now + 600);
        assert!((lapsed.ease - 2.3).abs() < 1e-9);

        let relearned = review(&lapsed, Rating::Good, now + 600);
        assert_eq!(relearned.state, CardState::Review);
        assert_eq!(relearned.interval_days, 5.0);
        assert_eq!(relearned.due, now + 600 + 5 * SECONDS_PER_DAY);
    }

    #[test]
    fn intervals_are_capped() {
        let now = 0;
        let mut state = SrsState::initial(now);
        state.state = CardState::Review;
        state.interval_days = MAX_INTERVAL_DAYS;
        state.ease = 5.0;
        let next = review(&state, Rating::Easy, now);
        assert_eq!(next.interval_days, MAX_INTERVAL_DAYS);
    }
}
