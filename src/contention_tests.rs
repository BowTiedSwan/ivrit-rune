//! Real WAL contention through independent connections, with no model calls.
use super::*;
use crate::enrichment::{Request, Response};
use rusqlite::Connection;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DATABASE: AtomicU64 = AtomicU64::new(0);

struct Database { path: PathBuf, writer: Connection }

impl Database {
    fn new() -> (Self, State) {
        let path = std::env::temp_dir().join(format!("ivrit-contention-{}-{}-{}.sqlite",
            std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap(),
            NEXT_DATABASE.fetch_add(1, Ordering::Relaxed)));
        let store = Store::open(&path).unwrap();
        store.use_interactive_timeout().unwrap();
        let writer = Connection::open(&path).unwrap();
        let mut state = State::load(true).unwrap();
        state.store = store;
        state.refresh();
        (Self { path, writer }, state)
    }

    fn lock(&self) { self.writer.execute_batch("BEGIN IMMEDIATE").unwrap(); }
    fn unlock(&self) { self.writer.execute_batch("COMMIT").unwrap(); }
    fn count(&self, table: &str) -> i64 {
        self.writer.query_row(&format!("SELECT count(*) FROM {table}"), [], |r|r.get(0)).unwrap()
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = self.writer.execute_batch("ROLLBACK");
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
    }
}

fn prepare(state: &State) -> (Request, Response) {
    let response: Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).unwrap();
    state.store.mark_word("he", "הופיעה", "", &response.content.example, now()).unwrap();
    let request = state.store.claim_enrichment(now()).unwrap().unwrap();
    (request, response)
}

#[test]
fn idle_maintenance_needs_no_write_lock_even_with_ready_jobs() {
    let (db, mut state) = Database::new();
    let (request, response) = prepare(&state);
    state.store.finish_enrichment(&request, &response, now()).unwrap();
    db.lock();
    state.store.recover_enrichment(now()).unwrap();
    assert!(state.store.claim_enrichment(now()).unwrap().is_none());
    state.store.repair_quiz_surfaces().unwrap();
    assert!(!state.poll_enrichment());
    assert!(state.error.is_empty());
    assert_eq!(db.count("card_presentations"), 1);
    db.unlock();
}

#[test]
fn blocked_rating_keeps_original_answer_and_time_and_commits_once() {
    let (db, mut state) = Database::new();
    let (request, response) = prepare(&state);
    state.store.finish_enrichment(&request, &response, now()).unwrap();
    state.start_review(false);
    state.revealed = true;
    let card_id = state.queue[0].id;
    db.lock();
    state.rate(Rating::Good);
    assert!(state.rating_pending());
    let at = state.pending_rating.unwrap().at;
    // Make the retry timestamp observably older without sleeping.
    state.pending_rating.as_mut().unwrap().at = at - 30;
    let at = at - 30;
    state.rate(Rating::Easy);
    state.start_review(false);
    assert!(!state.poll_rating());
    assert_eq!(state.queue[0].id, card_id);
    assert!(state.revealed);
    assert_eq!(state.reviewed, 0);
    assert_eq!(db.count("review_log"), 0);
    assert!(state.error.is_empty());
    db.unlock();
    assert!(state.poll_rating());
    assert!(!state.poll_rating());
    state.rate(Rating::Easy);
    assert_eq!(state.reviewed, 1);
    assert!(state.queue.is_empty());
    assert!(!state.rating_pending());
    assert_eq!(db.count("review_log"), 1);
    let saved: (i64, String, i64) = db.writer.query_row(
        "SELECT card_id,rating,reviewed_at FROM review_log", [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(saved, (card_id, "good".into(), at));
    let schedule: (i64, i64) = db.writer.query_row("SELECT last_review,due FROM srs_state WHERE card_id=?1",
        [card_id], |r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(schedule, (at, at + 600));
}

#[test]
fn generated_response_survives_contention_and_expired_lease_without_regeneration() {
    let (db, mut state) = Database::new();
    let (request, response) = prepare(&state);
    let expected = response.content.presentation.clone().unwrap();
    // A slow importer can hold the lock past the job's normal lease.
    db.writer.execute("UPDATE enrichment_jobs SET started_at=?1", [now()-600]).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    state.enrichment_result = Some(receive);
    send.send((request, Ok(response))).unwrap();
    db.lock();
    assert!(!state.poll_enrichment());
    assert!(!state.poll_enrichment());
    assert!(state.enrichment_result.is_none());
    assert!(state.enrichment_completion.is_some());
    assert!(state.error.is_empty());
    assert_eq!(db.count("card_presentations"), 0);
    db.unlock();
    assert!(state.poll_enrichment());
    assert!(!state.poll_enrichment());
    assert!(state.enrichment_completion.is_none());
    assert!(state.enrichment_result.is_none());
    let card = state.store.due_cards(now(), 8).unwrap().remove(0);
    assert_eq!(card.presentation.unwrap(), expected);
    let job: (String, i64) = db.writer.query_row("SELECT status,attempts FROM enrichment_jobs", [],
        |r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(job, ("ready".into(), 1));
    assert_eq!(db.count("card_presentations"), 1);
}

#[test]
fn generation_failure_is_retained_until_failure_status_can_be_saved() {
    let (db, mut state) = Database::new();
    let (request, _) = prepare(&state);
    state.enrichment_completion = Some((request, Err("Generation unavailable".into())));
    db.lock();
    assert!(!state.poll_enrichment());
    assert!(state.enrichment_completion.is_some());
    assert!(state.error.is_empty());
    db.unlock();
    assert!(state.poll_enrichment());
    assert!(state.enrichment_completion.is_none());
    assert!(state.enrichment_result.is_none());
    let word = &state.words[0];
    assert_eq!(word.enrichment_status, "failed");
    assert_eq!(word.enrichment_error, "Generation unavailable");
}

#[test]
fn busy_claim_and_recovery_defer_without_error_banner_or_model_call() {
    let (db, mut state) = Database::new();
    state.store.mark_word("he", "הופיעה", "", "", now()).unwrap();
    db.lock();
    let error = state.store.claim_enrichment(now()).unwrap_err().context("claiming a word");
    assert!(database_busy(&error));
    assert!(!state.poll_enrichment());
    assert!(state.error.is_empty());
    assert!(state.enrichment_result.is_none());
    db.unlock();
    state.store.claim_enrichment(now()-600).unwrap().unwrap();
    db.lock();
    assert!(!state.poll_enrichment());
    assert!(state.error.is_empty());
    db.unlock();
    state.store.recover_enrichment(now()).unwrap();
    assert!(state.store.claim_enrichment(now()).unwrap().is_some());
}

#[test]
fn genuine_rating_error_is_reported_and_can_be_retried_manually() {
    let (db, mut state) = Database::new();
    let (request, response) = prepare(&state);
    state.store.finish_enrichment(&request, &response, now()).unwrap();
    state.start_review(false);
    state.revealed = true;
    db.writer.execute("UPDATE cards SET eligible=0", []).unwrap();
    state.rate(Rating::Good);
    assert!(!state.rating_pending());
    assert!(state.error.contains("cannot be reviewed"));
    assert_eq!(state.queue.len(), 1);
    assert_eq!(state.reviewed, 0);
    assert_eq!(db.count("review_log"), 0);
    assert!(!database_busy(&anyhow::anyhow!("database is locked")), "Classification must use SQLite codes, not message text");
}
