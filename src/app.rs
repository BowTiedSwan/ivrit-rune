use std::{collections::HashSet, path::PathBuf, time::Duration};
use anyhow::{Context, Result};
use chrono::{Local, Timelike};
use rune::{AppSpec, Key, KeyEvent, TextEdit, Tx};
use crate::{platform, reminders::{Event, Reminders}, scheduler::Rating, store::*};

pub const TITLE: &str = "Ivrit — Hebrew, in context";
pub const TOPICS: &[(&str, &str)] = &[("all", "All stories"), ("daily-life", "Everyday"),
    ("travel", "Travel"), ("relationships", "Relationships"), ("family", "Family"),
    ("judaism", "Judaism"), ("sports", "Sports"), ("technology", "Technology"), ("work", "Work")];

#[derive(Clone, Copy, PartialEq)]
pub enum Page { Home, Reader, Review, Sessions, Words, Decks, Complete }

type EnrichmentCompletion = (crate::enrichment::Request, Result<crate::enrichment::Response, String>);

#[derive(Clone, Copy)]
struct PendingRating { card_id: i64, rating: Rating, at: i64 }

pub struct State {
    pub store: Store,
    pub stories: Vec<Story>,
    pub page: Page,
    pub topic: String,
    pub level: String,
    pub story_index: usize,
    pub selected: HashSet<String>,
    pub read: HashSet<String>,
    pub stats: Stats,
    pub sessions: Vec<StudySession>,
    pub decks: Vec<DeckSummary>,
    pub selected_deck: Option<String>,
    pub deck_words: Vec<DeckWord>,
    pub deck_query: TextEdit,
    pub deck_offset: usize,
    pub words: Vec<MarkedWord>,
    pub queue: Vec<ReviewCard>,
    pub revealed: bool,
    pub reviewed: usize,
    pub intervals: [i64; 4],
    pub focused: bool,
    pub ambient_review: bool,
    pub focus_end: Option<i64>,
    pub session_minutes: u32,
    pub new_hour: u32,
    pub new_minute: u32,
    pub reminders_enabled: bool,
    pub reminders: Reminders,
    pub now: i64,
    pub message: String,
    pub error: String,
    pub headless: bool,
    pub dock_hover: bool,
    pub editor_surface: Option<String>,
    pub editor_definition: TextEdit,
    pub editor_example: TextEdit,
    pub importing: bool,
    pub choosing_decks: bool,
    import_result: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    enrichment_result: Option<std::sync::mpsc::Receiver<EnrichmentCompletion>>,
    enrichment_completion: Option<EnrichmentCompletion>,
    pending_rating: Option<PendingRating>,
    last_poll: i64,
}

pub fn now() -> i64 { chrono::Utc::now().timestamp() }

pub fn data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("IVRIT_DATA_DIR") { return PathBuf::from(path); }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/Ivrit")
}

impl State {
    pub(crate) fn load(headless: bool) -> Result<Self> {
        let store = if headless { Store::memory()? } else {
            let dir = data_path();
            std::fs::create_dir_all(&dir)?;
            Store::open(&dir.join("ivrit.sqlite3"))?
        };
        store.seed_content(include_str!("../content/stories.json"), include_str!("../content/lexicon.json"))?;
        store.seed_content("[]", include_str!("../content/story-lexicon.json"))?;
        let now = now();
        store.repair_quiz_surfaces()?;
        store.queue_missing_content(now)?;
        store.recover_enrichment(now)?;
        let stories = store.stories()?;
        let read = serde_json::from_str(&store.setting("read_stories")?.unwrap_or_else(|| "[]".into()))
            .unwrap_or_default();
        let reminders_enabled = store.setting("reminders_enabled")?.as_deref() == Some("true");
        let quiet_until = store.setting("quiet_until")?.and_then(|v| v.parse().ok()).unwrap_or(0);
        let level = store.setting("level")?.unwrap_or_else(|| "gimel".into());
        let level = if level == "advanced" {
            store.set_setting("level", "hei")?;
            "hei".into()
        } else { level };
        if store.setting("initialized")?.is_none() {
            store.add_session(8, 0, 10)?;
            store.set_setting("initialized", "true")?;
        }
        store.use_interactive_timeout()?;
        Ok(Self { stats: store.stats(now)?, sessions: store.sessions()?, decks: store.decks()?,
            words: store.marked_words()?, store, stories, page: Page::Home, topic: "all".into(), level,
            selected_deck: None, deck_words: vec![], deck_query: TextEdit::new(""), deck_offset: 0,
            story_index: 0, selected: HashSet::new(), read, queue: vec![], revealed: false,
            reviewed: 0, intervals: [60, 360, 600, 345600], focused: false, ambient_review: false, focus_end: None,
            session_minutes: 10, new_hour: 8, new_minute: 0, reminders_enabled,
            reminders: Reminders { quiet_until, ..Reminders::default() }, now, message: String::new(),
            error: String::new(), headless, dock_hover: false, last_poll: 0,
            editor_surface: None, editor_definition: TextEdit::new(""), editor_example: TextEdit::new(""),
            importing: false, choosing_decks: false, import_result: None, enrichment_result: None,
            enrichment_completion: None, pending_rating: None })
    }

    pub fn report<T>(&mut self, result: Result<T>) -> Option<T> {
        match result { Ok(v) => Some(v), Err(e) => { self.error = format!("{e:#}"); None } }
    }

    pub fn refresh(&mut self) {
        if let Some(v) = self.report(self.store.stats(self.now)) { self.stats = v; }
        if let Some(v) = self.report(self.store.sessions()) { self.sessions = v; }
        if let Some(v) = self.report(self.store.marked_words()) { self.words = v; }
        if let Some(v) = self.report(self.store.decks()) { self.decks = v; }
        for card in &mut self.queue {
            if let Ok(p) = self.store.card_presentation(card.id) { card.presentation = p; }
        }
    }

    pub fn filtered_stories(&self) -> Vec<usize> {
        self.stories.iter().enumerate().filter(|(_, s)|
            (self.topic == "all" || s.topic == self.topic) && (self.level == "all" || s.level == self.level))
            .map(|(i, _)| i).collect()
    }

    pub fn set_level(&mut self, level: &str) {
        self.level = level.into();
        self.report(self.store.set_setting("level", level));
    }

    pub fn open_story(&mut self, index: usize) {
        if index >= self.stories.len() { return; }
        self.story_index = index;
        self.selected.clear();
        self.message.clear();
        self.page = Page::Reader;
    }

    pub fn start_reading(&mut self) {
        let indices = self.filtered_stories();
        if let Some(&i) = indices.iter().find(|&&i| !self.read.contains(&self.stories[i].id)).or(indices.first()) {
            self.open_story(i);
            self.start_focus();
        }
    }

    pub fn start_focus(&mut self) {
        self.focused = true;
        self.focus_end = Some(now() + i64::from(self.session_minutes) * 60);
        if !self.headless { platform::focus(true); }
    }

    pub fn end_focus(&mut self) {
        self.focused = false;
        self.ambient_review = false;
        self.focus_end = None;
        self.reminders.warning_at = None;
        self.reminders.pending_since = None;
        self.reminders.quiet_until = now() + 300;
        if !self.headless { platform::compact(false); platform::focus(false); }
    }

    pub fn mark(&mut self, word: &str, context: &str) {
        let story = &self.stories[self.story_index];
        let result = self.store.mark_word(&story.language, word, &story.id, context, now());
        if self.report(result).is_some() {
            self.selected.insert(word.to_string());
            self.message = format!("{word}  ·  Saved for later. Keep reading.");
            self.refresh();
        }
    }

    pub fn finish_story(&mut self) {
        self.read.insert(self.stories[self.story_index].id.clone());
        match serde_json::to_string(&self.read) {
            Ok(value) => { self.report(self.store.set_setting("read_stories", &value)); },
            Err(e) => self.error = e.to_string(),
        }
        self.message = "Story finished. Choose another or review your words.".into();
        self.page = Page::Home;
    }

    pub fn start_review(&mut self, focus: bool) {
        // Keep the current queue and accepted rating until its write commits.
        if self.rating_pending() { self.page = Page::Review; return; }
        self.now = now();
        if let Some(cards) = self.report(self.store.due_cards(self.now, 8)) {
            self.queue = cards;
            self.reviewed = 0;
            self.revealed = false;
            self.page = Page::Review;
            self.update_intervals();
            if focus && !self.queue.is_empty() { self.start_focus(); }
        }
    }

    pub fn update_intervals(&mut self) {
        if let Some(c) = self.queue.first() {
            if let Some(v) = self.report(self.store.preview_intervals(c.id, self.now)) { self.intervals = v; }
        }
    }

    pub fn rate(&mut self, rating: Rating) {
        if !self.revealed || self.rating_pending() { return; }
        if self.queue.first().is_some_and(|c|c.presentation.is_none()) { return; }
        if let Some(c) = self.queue.first() {
            self.pending_rating = Some(PendingRating { card_id: c.id, rating, at: now() });
            self.poll_rating();
        }
    }

    pub fn rating_pending(&self) -> bool { self.pending_rating.is_some() }

    fn poll_rating(&mut self) -> bool {
        let Some(pending) = self.pending_rating else { return false; };
        match self.store.rate(pending.card_id, pending.rating, pending.at) {
            Err(e) if database_busy(&e) => return false,
            Err(e) => {
                self.pending_rating = None;
                self.report::<()>(Err(e));
                return true;
            }
            Ok(()) => self.pending_rating = None,
        }
        if self.queue.first().is_some_and(|c|c.id == pending.card_id) {
            self.queue.remove(0);
            self.reviewed += 1;
            self.revealed = false;
            self.now = now();
            self.refresh();
            self.update_intervals();
            if self.queue.is_empty() && self.page == Page::Review { self.page = Page::Complete; }
        }
        true
    }

    pub fn pause(&mut self, minutes: u32) {
        if self.ambient_review {
            self.end_focus();
            self.page = Page::Home;
            if !self.headless { platform::hide_main(); }
        }
        self.reminders.pause(now(), minutes);
        let value = self.reminders.quiet_until.to_string();
        self.report(self.store.set_setting("quiet_until", &value));
        self.message = format!("Quiet time for {minutes} minutes. Your review schedule is preserved.");
        self.dock_hover = false;
    }

    pub fn resume(&mut self) {
        self.reminders.quiet_until = 0;
        self.reminders.warning_at = None;
        self.reminders.pending_since = None;
        self.report(self.store.set_setting("quiet_until", "0"));
        self.message = "Reminders resumed.".into();
    }

    pub fn toggle_reminders(&mut self) {
        self.reminders_enabled = !self.reminders_enabled;
        self.reminders.warning_at = None;
        self.reminders.pending_since = None;
        self.report(self.store.set_setting("reminders_enabled", if self.reminders_enabled { "true" } else { "false" }));
        if self.reminders_enabled && !self.headless { platform::request_notifications(); }
    }

    pub fn add_session(&mut self) {
        if self.report(self.store.add_session(self.new_hour, self.new_minute, self.session_minutes)).is_some() {
            self.refresh();
            self.message = "Daily session added. Times follow your Mac’s local timezone.".into();
        }
    }

    pub fn navigate(&mut self, page: Page) {
        self.page = page;
        self.editor_surface = None;
        self.dock_hover = false;
        self.refresh();
    }

    pub fn edit_word(&mut self, surface: &str) {
        self.editor_surface = Some(surface.into());
        if let Some((definition,example)) = self.report(self.store.word_content(surface)) {
            self.editor_definition = TextEdit::new(&definition);
            self.editor_example = TextEdit::new(&example);
        }
    }

    pub fn retry_word(&mut self, surface: &str) {
        self.report(self.store.retry_enrichment(surface, now()));
        self.refresh();
    }

    fn poll_enrichment(&mut self) -> bool {
        let mut changed = false;
        if let Some(completion) = self.enrichment_result.as_ref().and_then(|r| r.try_recv().ok()) {
            self.enrichment_result = None;
            self.enrichment_completion = Some(completion);
        }
        if let Some((request, mut result)) = self.enrichment_completion.take() {
            if let Ok(response) = &result {
                match self.store.finish_enrichment(&request,response,now()) {
                    Err(e) if database_busy(&e) => {
                        // A completed model call is kept intact while SQLite is busy.
                        // Do not expire its lease or start another request meanwhile.
                        self.enrichment_completion = Some((request,result));
                        return changed;
                    }
                    Err(e) => result = Err(format!("{e:#}")),
                    Ok(()) => {}
                }
            }
            if let Err(error) = &result {
                if let Err(e) = self.store.fail_enrichment(request.word_id,error,now()) {
                    if !database_busy(&e) {
                        let error = format!("{e:#}");
                        changed |= self.error != error;
                        self.error = error;
                    }
                    self.enrichment_completion = Some((request,result));
                    return changed;
                }
            }
            self.refresh();
            changed = true;
        }
        if self.enrichment_result.is_none() {
            if let Err(e) = self.store.recover_enrichment(now()) {
                if database_busy(&e) { return changed; }
                let error = format!("{e:#}");
                changed |= self.error != error;
                self.error = error;
                return changed;
            }
            let request = match self.store.claim_enrichment(now()) {
                Ok(request) => request,
                Err(e) if database_busy(&e) => return changed,
                Err(e) => {
                    let error = format!("{e:#}");
                    changed |= self.error != error;
                    self.error = error;
                    return changed;
                }
            };
            if let Some(request) = request {
                let (send,receive) = std::sync::mpsc::channel();
                self.enrichment_result = Some(receive);
                std::thread::spawn(move || {
                    let result = crate::enrichment::generate(&request).map_err(|e| format!("{e:#}"));
                    let _ = send.send((request,result));
                });
                self.refresh();
                changed = true;
            }
        }
        changed
    }

    pub fn save_word(&mut self) {
        let Some(surface) = self.editor_surface.as_deref() else { return; };
        if !self.editor_definition.text.chars().any(|c| ('א'..='ת').contains(&c))
            || !self.editor_example.text.chars().any(|c| ('א'..='ת').contains(&c)) {
            self.error = "Please write a definition and an example sentence in Hebrew.".into();
            return;
        }
        let result = self.store.save_definition("he", surface, &self.editor_definition.text, &self.editor_example.text, now());
        if self.report(result).is_some() {
            self.editor_surface = None;
            self.message = "Hebrew meaning saved. This word is ready for review.".into();
            self.refresh();
        }
    }

    pub fn import_decks(&mut self) {
        if self.headless || self.importing || self.choosing_decks { return; }
        self.choosing_decks = platform::begin_choose_decks();
    }

    fn import_paths(&mut self, paths: Vec<String>) {
        if paths.is_empty() || self.importing { return; }
        let resources = std::env::current_exe().ok().and_then(|p| p.parent()?.parent().map(|p| p.join("Resources")));
        let script = resources.map(|p| p.join("scripts/import_anki.py"))
            .filter(|p| p.exists()).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/import_anki.py"));
        let db = data_path().join("ivrit.sqlite3");
        let (send, receive) = std::sync::mpsc::channel();
        self.importing = true;
        self.import_result = Some(receive);
        self.message = "Importing decks in the background…".into();
        std::thread::spawn(move || {
            let result = std::process::Command::new("python3").arg(script).arg("--db").arg(db).args(paths).output()
                .map_err(|e| format!("Could not start Python 3 importer: {e}"))
                .and_then(|o| if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) }
                    else { Err(String::from_utf8_lossy(&o.stderr).to_string()) });
            let _ = send.send(result);
        });
    }

    pub fn browse_deck(&mut self, id: &str) {
        self.selected_deck = Some(id.into());
        self.deck_query = TextEdit::new("");
        self.load_deck_words(0);
    }

    pub fn load_deck_words(&mut self, offset: usize) {
        if let Some(id) = self.selected_deck.as_deref() {
            let result = self.store.deck_words(id, &self.deck_query.text, offset);
            if let Some(words) = self.report(result) { self.deck_words = words; self.deck_offset = offset; }
        }
    }

    pub fn collect_deck_word(&mut self, index: usize) {
        let Some(word) = self.deck_words.get(index) else { return; };
        let result = self.store.mark_word(&word.language, &word.surface, "", &word.context, now());
        if self.report(result).is_some() {
            self.message = "Saved to My words. Words with Hebrew meanings are ready for review.".into();
            self.refresh();
            self.load_deck_words(self.deck_offset);
        }
    }
}

fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    if s.headless { return false; }
    tx.wake_after(Duration::from_millis(500));
    let mut changed = s.poll_rating();
    changed |= s.poll_enrichment();
    if s.choosing_decks {
        if let Some(paths) = platform::poll_chosen_decks() {
            s.choosing_decks = false;
            s.import_paths(paths);
            changed = true;
        }
    }
    if let Some(result) = s.import_result.as_ref().and_then(|r| r.try_recv().ok()) {
        s.importing = false;
        s.import_result = None;
        match result {
            Ok(_) => { s.message = "Decks imported. Original fields and media references are preserved.".into(); s.refresh(); },
            Err(e) => s.error = e,
        }
        changed = true;
    }
    while let Some(action) = platform::poll_action() {
        changed = true;
        match action {
            platform::Action::Read => s.start_reading(),
            platform::Action::Review => s.start_review(true),
            platform::Action::Sessions => s.navigate(Page::Sessions),
            platform::Action::Pause(minutes) => s.pause(minutes),
            platform::Action::Resume => s.resume(),
            platform::Action::Quit => { s.end_focus(); tx.quit(); },
            platform::Action::FocusDismissed => s.end_focus(),
        }
    }
    let current = now();
    if current == s.last_poll { return changed; }
    s.last_poll = current;
    s.now = current;
    if s.focused {
        if s.focus_end.is_some_and(|end| current >= end) && s.page != Page::Complete {
            s.page = Page::Complete;
            s.message = "Your focused time is complete. Keep going, or take it into your day.".into();
        }
        return true;
    }
    // Query just the tiny due count each second; refresh full content only on actions.
    if let Ok(stats) = s.store.stats(current) {
        changed |= stats.due != s.stats.due;
        s.stats = stats;
    }
    if s.reminders_enabled && current >= s.reminders.quiet_until {
        let local = Local::now();
        let stamp = local.format("%Y-%m-%d").to_string();
        let daily = s.sessions.iter().find(|v| v.enabled && v.hour == local.hour() && v.minute == local.minute())
            .map(|v| (v.id, v.duration_minutes));
        if let Some((id, duration)) = daily {
            let key = format!("session-fired-{id}");
            if s.store.setting(&key).ok().flatten().as_deref() != Some(&stamp) {
                if s.report(s.store.set_setting(&key, &stamp)).is_some() {
                    s.session_minutes = duration;
                    s.start_reading();
                    return true;
                }
            }
        }
    }
    if s.reminders.pending_since.is_some() {
        let status = platform::notification_status();
        if status != 0 {
            s.reminders.acknowledge(current, status > 0);
            s.message = if status > 0 { "Review notification scheduled. Your focus card opens in one minute." }
                else { "The notification could not be scheduled. Background review postponed." }.into();
            changed = true;
        }
    }
    match s.reminders.tick(current, s.stats.due > 0, s.reminders_enabled,
        s.page == Page::Reader || s.choosing_decks || s.editor_surface.is_some() || (s.page == Page::Review && !s.queue.is_empty())) {
        Event::Warn => {
            let submitted = platform::notify("A little Hebrew?", "Your review is due. A focus card will open in one minute. Pause from the א dock.");
            s.message = if submitted { "Requesting a review notification…" }
                else { "Reviews are due. Enable Ivrit notifications in System Settings to allow background focus cards." }.into();
            if !submitted {
                // Never interrupt without first being able to send the requested warning.
                s.reminders.acknowledge(current, false);
            }
            changed = true;
        }
        Event::Present => {
            s.start_review(true);
            if !s.queue.is_empty() { s.ambient_review = true; platform::compact(true); }
            changed = true;
        }
        Event::None => {},
    }
    changed
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    match &e.key {
        Key::Escape => { s.end_focus(); s.page = Page::Home; true },
        Key::Command('q') => { s.end_focus(); tx.quit(); true },
        Key::Text(v) if v == " " && s.page == Page::Review => { s.revealed = true; true },
        Key::Text(v) if ["1", "2", "3", "4"].contains(&v.as_str()) && s.page == Page::Review && s.revealed => {
            s.rate([Rating::Again, Rating::Hard, Rating::Good, Rating::Easy][v.as_bytes()[0] as usize - '1' as usize]); true
        }
        _ => false,
    }
}

fn review_scene(s: &mut State) {
    let response: crate::enrichment::Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).expect("preview fixture");
    let _ = s.store.mark_word("he","הופיעה","",&response.content.example,now());
    if let Ok(Some(request)) = s.store.claim_enrichment(now()) {
        let _ = s.store.finish_enrichment(&request,&response,now());
    }
    s.start_review(false);
}

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.iter().any(|a| a == "--init-db") {
        let state = State::load(false).context("initializing local learning database")?;
        println!("{} stories, {} decks; database: {}", state.stories.len(), state.decks.len(), data_path().join("ivrit.sqlite3").display());
        return Ok(());
    }
    let headless = args.iter().any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--script" | "--headless"));
    let state = State::load(headless).context("loading local learning database")?;
    let spec = AppSpec { min_size: Some((900.0, 680.0)), poll: Some(poll), on_key: Some(on_key),
        scenes: &[("reader", |s| s.open_story(0)), ("review", review_scene),
            ("ambient", |s| { review_scene(s); s.ambient_review = true; }),
            ("answer", |s| { review_scene(s); s.revealed = true; }),
            ("sessions", |s| s.page = Page::Sessions), ("words", |s| s.page = Page::Words),
            ("decks", |s| s.page = Page::Decks), ("complete", |s| { s.page = Page::Complete; s.reviewed = 8; })],
        ..AppSpec::new(TITLE, (1180.0, 820.0), || unreachable!("state provided by App::init"), crate::ui::view) };
    rune::App::new(spec).init(move || state).keep_running()
        .on_ready(move |_| { if !headless { platform::initialize(); } })
        .on_close(|s, _| { s.end_focus(); s.page = Page::Home; })
        .on_quit(|s, _| s.end_focus())
        .try_run().map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
#[path = "contention_tests.rs"]
mod contention_tests;
