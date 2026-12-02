//! Deadline policy is independent from native delivery and the UI clock.
//! A newly due batch receives one warning, then a full minute before interruption.
#[derive(Default, Debug)]
pub struct Reminders {
    pub warning_at: Option<i64>,
    pub pending_since: Option<i64>,
    pub quiet_until: i64,
}

#[derive(Debug, PartialEq)]
pub enum Event { None, Warn, Present }

impl Reminders {
    pub fn pause(&mut self, now: i64, minutes: u32) {
        self.quiet_until = now + i64::from(minutes) * 60;
        self.warning_at = None;
        self.pending_since = None;
    }

    /// Begin the minute only after macOS accepts the notification request.
    /// OS Focus settings can still suppress a visible banner.
    pub fn acknowledge(&mut self, now: i64, accepted: bool) {
        if self.pending_since.take().is_none() { return; }
        self.warning_at = if accepted { Some(now) } else { None };
        if !accepted { self.quiet_until = now + 300; }
    }

    pub fn tick(&mut self, now: i64, has_due: bool, enabled: bool, studying: bool) -> Event {
        if !enabled || !has_due || studying || now < self.quiet_until {
            self.warning_at = None;
            self.pending_since = None;
            return Event::None;
        }
        if let Some(started) = self.pending_since {
            if now >= started + 15 { self.acknowledge(now, false); }
            return Event::None;
        }
        match self.warning_at {
            None => { self.pending_since = Some(now); Event::Warn }
            Some(t) if now >= t + 60 => {
                self.warning_at = None;
                self.quiet_until = now + 300;
                Event::Present
            }
            _ => Event::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_cancels_pending_interruption_and_resume_gets_a_fresh_minute() {
        let mut r = Reminders::default();
        assert_eq!(r.tick(100, true, true, false), Event::Warn);
        r.acknowledge(100, true);
        assert_eq!(r.tick(159, true, true, false), Event::None);
        r.pause(159, 30);
        assert_eq!(r.tick(160, true, true, false), Event::None);
        assert_eq!(r.tick(1959, true, true, false), Event::Warn);
        r.acknowledge(1959, true);
        assert_eq!(r.tick(2018, true, true, false), Event::None);
        assert_eq!(r.tick(2019, true, true, false), Event::Present);
    }
    #[test]
    fn manual_study_or_empty_queue_cancels_warning() {
        let mut r = Reminders::default();
        assert_eq!(r.tick(0, true, true, false), Event::Warn);
        r.acknowledge(0, true);
        assert_eq!(r.tick(60, true, true, true), Event::None);
        assert_eq!(r.tick(61, false, true, false), Event::None);
        assert_eq!(r.tick(62, true, true, false), Event::Warn);
        assert_eq!(r.tick(122, true, false, false), Event::None);
    }
    #[test]
    fn notification_acceptance_starts_a_full_minute_and_failures_never_present() {
        let mut r = Reminders::default();
        assert_eq!(r.tick(100,true,true,false),Event::Warn);
        assert_eq!(r.tick(105,true,true,false),Event::None);
        r.acknowledge(105,true);
        assert_eq!(r.tick(164,true,true,false),Event::None);
        assert_eq!(r.tick(165,true,true,false),Event::Present);
        assert_eq!(r.tick(465,true,true,false),Event::Warn);
        r.acknowledge(466,false);
        assert_eq!(r.tick(526,true,true,false),Event::None);
        assert_eq!(r.tick(766,true,true,false),Event::Warn);
        assert_eq!(r.tick(781,true,true,false),Event::None);
        assert!(r.warning_at.is_none());
        assert!(r.pending_since.is_none());
        r.acknowledge(782,true); // Ignore a stale callback after timeout.
        assert_eq!(r.tick(842,true,true,false),Event::None);
    }
}
