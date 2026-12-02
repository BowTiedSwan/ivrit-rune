//! SQLite persistence for Ivrit Rune.
//!
//! The public surface is intentionally small.  All timestamps are Unix seconds
//! supplied by the caller (except `seed_content` / session bookkeeping, which
//! use the wall clock because no timestamp parameter exists in their API).

use crate::scheduler::{self, CardState, SrsState};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

pub use crate::scheduler::Rating;

const SCHEMA: &str = include_str!("../migrations/001_initial.sql");

/// A reading story.  JSON field names match the content files exactly
/// (`targetWords`, `estimatedMinutes`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub id: String,
    pub language: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub topic: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub paragraphs: Vec<String>,
    #[serde(default, rename = "targetWords")]
    pub target_words: Vec<String>,
    #[serde(default, rename = "estimatedMinutes")]
    pub estimated_minutes: u32,
}

/// A lexicon entry.  `definition` and `example` are strings (possibly empty);
/// callers must only display them once `contains_hebrew(definition)` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lexeme {
    pub id: String,
    pub language: String,
    pub lemma: String,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub forms: Vec<String>,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default, rename = "partOfSpeech")]
    pub part_of_speech: String,
    #[serde(default)]
    pub definition: String,
    #[serde(default)]
    pub example: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckSummary {
    pub id: String,
    pub name: String,
    pub note_count: usize,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct DeckWord {
    pub language: String,
    pub surface: String,
    pub context: String,
    pub ready: bool,
    pub collected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkedWord {
    pub surface: String,
    pub context: String,
    /// True only when this word has a card with a real Hebrew definition.
    pub ready: bool,
    pub enrichment_status: String,
    pub enrichment_error: String,
}

/// A card eligible to be shown in the review UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewCard {
    pub id: i64,
    pub language: String,
    pub surface: String,
    pub definition: Option<String>,
    pub example: Option<String>,
    pub context: String,
    #[serde(default)]
    pub presentation: Option<crate::enrichment::Presentation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudySession {
    pub id: i64,
    pub hour: u32,
    pub minute: u32,
    pub duration_minutes: u32,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Stats {
    pub marked: usize,
    pub due: usize,
    pub learned: usize,
    pub pending: usize,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StringOrVec {
    One(String),
    Many(Vec<String>),
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<StringOrVec>::deserialize(deserializer).map(|value| match value {
        None => Vec::new(),
        Some(StringOrVec::One(value)) => {
            if value.trim().is_empty() {
                Vec::new()
            } else {
                vec![value]
            }
        }
        Some(StringOrVec::Many(values)) => values,
    })
}

/// A scheduler-state row as loaded from SQLite.
struct LexemeMatch {
    id: String,
    definition: Option<String>,
    example: Option<String>,
}

pub struct Store {
    conn: Connection,
}

pub fn database_busy(error: &anyhow::Error) -> bool {
    error.chain().any(|e| matches!(e.downcast_ref::<rusqlite::Error>(),
        Some(rusqlite::Error::SqliteFailure(code,_)) if matches!(code.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)))
}

impl Store {
    fn write_transaction(&self) -> Result<Transaction<'_>> {
        // Reserve the writer before reading: a deferred WAL snapshot cannot
        // always be promoted after another connection has committed a write.
        Ok(Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?)
    }

    pub fn use_interactive_timeout(&self) -> Result<()> {
        self.conn.busy_timeout(Duration::from_millis(100))?;
        Ok(())
    }
    /// Open (or create) a database file.  Parent directories are created.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating database directory {}", parent.display()))?;
            }
        }

        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        let store = Self::from_connection(conn, true)?;
        Ok(store)
    }

    /// An isolated in-memory database, useful for tests and previews.
    pub fn memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("opening in-memory database")?;
        Self::from_connection(conn, false)
    }

    fn from_connection(conn: Connection, file_backed: bool) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        if file_backed {
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        }
        conn.execute_batch(SCHEMA).context("initializing schema")?;
        Ok(Self { conn })
    }

    // ------------------------------------------------------------------
    // Content
    // ------------------------------------------------------------------

    /// Idempotently load stories and lexicon entries.
    ///
    /// Both inputs may be either a JSON array or an object containing a
    /// `stories` / `lexicon` (or first array) property.  Empty strings are
    /// treated as empty lists, so callers can run a story-only or lexicon-only
    /// seed pass.
    ///
    /// User-authored lexemes (`source = 'user'`) are never overwritten.  Any
    /// newly seeded Hebrew definition automatically promotes matching pending
    /// marked words.
    pub fn seed_content(&self, stories_json: &str, lexicon_json: &str) -> Result<()> {
        let stories: Vec<Story> = parse_collection(stories_json, &["stories", "items"])?;
        let lexemes: Vec<Lexeme> = parse_collection(lexicon_json, &["lexicon", "lexemes", "items"])?;
        let now = now_unix();
        let tx = self.write_transaction()?;

        for (index, story) in stories.iter().enumerate() {
            if story.id.trim().is_empty() {
                bail!("story at index {index} has an empty id");
            }
            ensure_language(&tx, &story.language, now)?;
            let raw = serde_json::to_string(story)?;
            tx.execute(
                "INSERT INTO stories (
                    id, language, level, topic, title, summary, paragraphs_json,
                    target_words_json, estimated_minutes, sort_order, raw_json,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                    language = excluded.language,
                    level = excluded.level,
                    topic = excluded.topic,
                    title = excluded.title,
                    summary = excluded.summary,
                    paragraphs_json = excluded.paragraphs_json,
                    target_words_json = excluded.target_words_json,
                    estimated_minutes = excluded.estimated_minutes,
                    sort_order = excluded.sort_order,
                    raw_json = excluded.raw_json,
                    updated_at = excluded.updated_at",
                params![
                    story.id.trim(),
                    normalize_language(&story.language),
                    story.level,
                    story.topic,
                    story.title,
                    story.summary,
                    serde_json::to_string(&story.paragraphs)?,
                    serde_json::to_string(&story.target_words)?,
                    story.estimated_minutes as i64,
                    index as i64,
                    raw,
                    now,
                ],
            )?;
        }

        for (index, lexeme) in lexemes.iter().enumerate() {
            if lexeme.id.trim().is_empty() {
                bail!("lexeme at index {index} has an empty id");
            }
            let language = normalize_language(&lexeme.language);
            ensure_language(&tx, &language, now)?;

            let lemma = lexeme.lemma.trim();
            let normalized = normalize_term(lemma);
            if normalized.is_empty() {
                // A lexeme without a usable surface cannot be matched; skip it
                // rather than storing an unusable row.
                continue;
            }

            // A user-authored entry for the same surface always wins.  Do not
            // create a duplicate seed row next to it.
            if has_user_lexeme(&tx, &language, &normalized)? {
                continue;
            }

            let mut forms: Vec<String> = vec![lemma.to_string()];
            forms.extend(lexeme.forms.iter().cloned());
            let mut uniq = HashSet::new();
            let forms: Vec<String> = forms
                .into_iter()
                .filter(|form| {
                    let key = normalize_term(form);
                    !key.is_empty() && uniq.insert(key)
                })
                .collect();
            let forms_json = serde_json::to_string(&forms)?;
            let raw = serde_json::to_string(lexeme)?;

            tx.execute(
                "INSERT INTO lexemes (
                    id, language, lemma, normalized, forms_json, level, topic,
                    part_of_speech, definition, example, source, metadata_json,
                    sort_order, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)
                 ON CONFLICT(id) DO UPDATE SET
                    language = excluded.language,
                    lemma = excluded.lemma,
                    normalized = excluded.normalized,
                    forms_json = excluded.forms_json,
                    level = excluded.level,
                    topic = excluded.topic,
                    part_of_speech = excluded.part_of_speech,
                    definition = excluded.definition,
                    example = excluded.example,
                    source = excluded.source,
                    metadata_json = excluded.metadata_json,
                    sort_order = excluded.sort_order,
                    updated_at = excluded.updated_at
                 WHERE lexemes.source <> 'user'",
                params![
                    lexeme.id.trim(),
                    language,
                    lemma,
                    normalized,
                    forms_json,
                    lexeme.level,
                    lexeme.topic,
                    lexeme.part_of_speech,
                    lexeme.definition.trim(),
                    lexeme.example.trim(),
                    if lexeme.source.trim().is_empty() {
                        "seed"
                    } else {
                        lexeme.source.trim()
                    },
                    raw,
                    index as i64,
                    now,
                ],
            )?;

            let stored_source: String = tx.query_row(
                "SELECT source FROM lexemes WHERE id = ?1",
                params![lexeme.id.trim()],
                |row| row.get(0),
            )?;

            if stored_source != "user" {
                tx.execute(
                    "DELETE FROM lexeme_forms WHERE lexeme_id = ?1",
                    params![lexeme.id.trim()],
                )?;
                for (ordinal, form) in forms.iter().enumerate() {
                    let form_normalized = normalize_term(form);
                    if form_normalized.is_empty() {
                        continue;
                    }
                    tx.execute(
                        "INSERT OR IGNORE INTO lexeme_forms
                            (lexeme_id, form, normalized, ordinal)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![lexeme.id.trim(), form, form_normalized, ordinal as i64],
                    )?;
                }
            }

            let stored: (String, String) = tx.query_row(
                "SELECT definition, example FROM lexemes WHERE id = ?1",
                params![lexeme.id.trim()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let (stored_definition, stored_example) = stored;

            // Promote pending marked words for every usable form, but never
            // let a seed overwrite a user-authored definition.
            if stored_definition.trim().is_empty() || !contains_hebrew(&stored_definition) {
                continue;
            }
            for form in forms.iter() {
                let form_normalized = normalize_term(form);
                if form_normalized.is_empty() {
                    continue;
                }
                if has_user_lexeme(&tx, &language, &form_normalized)? {
                    continue;
                }
                promote_pending(
                    &tx,
                    &language,
                    &form_normalized,
                    lexeme.id.trim(),
                    &stored_definition,
                    &stored_example,
                    now,
                )?;
            }
            // Refresh corrected seeded text on already-collected cards linked
            // to this exact lexeme. Never choose another sense by surface alone,
            // overwrite personal text, or touch the learner's SRS state/history.
            if stored_source != "user" {
                tx.execute(
                    "UPDATE cards SET definition = ?2,
                        example = CASE WHEN trim(?3)<>'' THEN ?3 ELSE example END, updated_at = ?4
                     WHERE lexeme_id = ?1 AND eligible = 1
                       AND NOT EXISTS (
                         SELECT 1 FROM lexeme_forms f JOIN lexemes l ON l.id = f.lexeme_id
                         WHERE l.source = 'user' AND l.language = cards.language
                           AND f.normalized = cards.normalized)",
                    params![lexeme.id.trim(), stored_definition, stored_example, now],
                )?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn stories(&self) -> Result<Vec<Story>> {
        let mut statement = self.conn.prepare(
            "SELECT id, language, level, topic, title, summary, paragraphs_json,
                    target_words_json, estimated_minutes
             FROM stories
             ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Story {
                id: row.get(0)?,
                language: row.get(1)?,
                level: row.get(2)?,
                topic: row.get(3)?,
                title: row.get(4)?,
                summary: row.get(5)?,
                paragraphs: json_vec(row.get::<_, String>(6)?),
                target_words: json_vec(row.get::<_, String>(7)?),
                estimated_minutes: row.get::<_, i64>(8)?.max(0) as u32,
            })
        })?;
        collect_rows(rows)
    }

    pub fn lexicon(&self) -> Result<Vec<Lexeme>> {
        let mut statement = self.conn.prepare(
            "SELECT id, language, lemma, forms_json, level, topic, part_of_speech,
                    definition, example, source
             FROM lexemes
             ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Lexeme {
                id: row.get(0)?,
                language: row.get(1)?,
                lemma: row.get(2)?,
                forms: json_vec(row.get::<_, String>(3)?),
                level: row.get(4)?,
                topic: row.get(5)?,
                part_of_speech: row.get(6)?,
                definition: row.get(7)?,
                example: row.get(8)?,
                source: row.get(9)?,
            })
        })?;
        collect_rows(rows)
    }

    /// Imported/local decks with the number of notes attached to each.
    pub fn decks(&self) -> Result<Vec<DeckSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT d.id, d.name, d.source, COUNT(n.id)
             FROM decks d
             LEFT JOIN notes n ON n.deck_id = d.id
             GROUP BY d.id, d.name, d.source
             ORDER BY d.name COLLATE NOCASE ASC, d.id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(DeckSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                note_count: row.get::<_, i64>(3)?.max(0) as usize,
                source: row.get(2)?,
            })
        })?;
        collect_rows(rows)
    }

    /// Browse distinct imported surfaces without enrolling template duplicates.
    pub fn deck_words(&self, deck_id: &str, query: &str, offset: usize) -> Result<Vec<DeckWord>> {
        let mut statement = self.conn.prepare(
            "SELECT c.language, c.surface, COALESCE(c.example, c.context), MAX(c.eligible),
                    EXISTS(SELECT 1 FROM marked_words m
                           WHERE m.language=c.language AND m.normalized=c.normalized)
             FROM cards c WHERE c.deck_id=?1 AND c.source='anki'
                AND (?2='' OR instr(c.normalized,?2)>0)
             GROUP BY c.language,c.normalized ORDER BY MIN(c.id) LIMIT 31 OFFSET ?3")?;
        let rows = statement.query_map(params![deck_id, normalize_term(query), offset as i64], |row| {
            Ok(DeckWord { language: row.get(0)?, surface: row.get(1)?, context: row.get(2)?,
                ready: row.get::<_,i64>(3)? != 0, collected: row.get(4)? })
        })?;
        collect_rows(rows)
    }

    /// Marked words in most-recently-marked order.  `ready` is true only when
    /// the word has a card with a real Hebrew definition.
    pub fn marked_words(&self) -> Result<Vec<MarkedWord>> {
        let mut statement = self.conn.prepare(
            "SELECT m.surface, m.context,
                    CASE WHEN c.id IS NOT NULL AND c.eligible = 1 THEN 1 ELSE 0 END,
                    COALESCE(j.status, ''), COALESCE(j.error, '')
             FROM marked_words m
              LEFT JOIN cards c ON c.marked_word_id = m.id
              LEFT JOIN enrichment_jobs j ON j.marked_word_id = m.id
             ORDER BY m.id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(MarkedWord {
                surface: row.get(0)?,
                context: row.get(1)?,
                ready: row.get::<_, i64>(2)? != 0,
                enrichment_status: row.get(3)?,
                enrichment_error: row.get(4)?,
            })
        })?;
        collect_rows(rows)
    }

    // ------------------------------------------------------------------
    // Marking, definitions and review
    // ------------------------------------------------------------------

    /// Catch up previously collected words too, without queuing imported decks.
    pub fn queue_missing_content(&self, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO enrichment_jobs(marked_word_id,updated_at)
             SELECT m.id, ?1 FROM marked_words m JOIN cards c ON c.marked_word_id=m.id
             LEFT JOIN card_presentations p ON p.card_id=c.id AND p.base_surface=c.surface
                AND p.base_definition=c.definition AND p.base_example=c.example
             WHERE m.language='he' AND (COALESCE(trim(c.definition),'')='' OR COALESCE(trim(c.example),'')='' OR p.card_id IS NULL)
             ON CONFLICT(marked_word_id) DO UPDATE SET status='pending',error='',updated_at=excluded.updated_at
             WHERE enrichment_jobs.status='ready'",
            params![now])?;
        Ok(())
    }

    /// Repair the known same-spelling deck display prompt from its explicit
    /// source field. Original notes, templates, card IDs and schedules survive.
    pub fn repair_quiz_surfaces(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT c.note_id,c.surface,c.normalized,n.fields_json
            FROM cards c JOIN notes n ON n.id=c.note_id
            WHERE c.source='anki' AND c.surface LIKE '%מה המשמעויות%'")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
        let repairs: Vec<_> = rows.collect::<std::result::Result<_,_>>()?;
        if repairs.is_empty() { return Ok(()); }
        let tx = self.write_transaction()?;
        for (note,old_surface,old_normalized,fields) in repairs {
            let fields: Value = serde_json::from_str(&fields)?;
            let Some(surface) = fields.get("WordNoNikkud").and_then(Value::as_str) else { continue; };
            if !surface.chars().all(|c| ('א'..='ת').contains(&c) || c==' ') || surface.trim().is_empty() { continue; }
            let normalized = normalize_term(surface);
            // If two separately collected entries already exist, keep both
            // schedules rather than deleting or merging a learner's history.
            let collision: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM marked_words WHERE language='he' AND normalized=?1)",
                params![normalized], |r| r.get(0))?;
            if !collision {
                tx.execute("UPDATE marked_words SET surface=?2,normalized=?3 WHERE language='he' AND normalized=?1 AND surface=?4",
                    params![old_normalized,surface,normalized,old_surface])?;
                tx.execute("UPDATE cards SET surface=?2,normalized=?3 WHERE marked_word_id IN
                    (SELECT id FROM marked_words WHERE language='he' AND normalized=?3) AND surface=?1",
                    params![old_surface,surface,normalized])?;
            }
            tx.execute("UPDATE cards SET surface=?2,normalized=?3 WHERE source='anki' AND note_id=?1",
                params![note,surface,normalized])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn recover_enrichment(&self, now: i64) -> Result<()> {
        // Requests are bounded to 185 seconds; leases prevent a restart or a
        // second app instance from immediately duplicating an in-flight call.
        let expired: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE status='running' AND started_at<?1-240)",params![now],|r|r.get(0))?;
        if !expired { return Ok(()); }
        self.conn.execute("UPDATE enrichment_jobs SET status='pending',error='Interrupted; resuming',updated_at=?1
            WHERE status='running' AND started_at < ?1-240", params![now])?;
        Ok(())
    }

    pub fn claim_enrichment(&self, now: i64) -> Result<Option<crate::enrichment::Request>> {
        let pending: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE status='pending')",[],|r|r.get(0))?;
        if !pending { return Ok(None); }
        let tx = self.write_transaction()?;
        let id: Option<i64> = tx.query_row(
            "UPDATE enrichment_jobs SET status='running',attempts=attempts+1,started_at=?1,updated_at=?1,error=''
             WHERE marked_word_id=(SELECT marked_word_id FROM enrichment_jobs WHERE status='pending' ORDER BY marked_word_id LIMIT 1)
             RETURNING marked_word_id", params![now], |r| r.get(0)).optional()?;
        let request = if let Some(id) = id {
            Some(tx.query_row("SELECT m.surface,m.context,COALESCE(c.definition,''),COALESCE(c.example,'')
                FROM marked_words m JOIN cards c ON c.marked_word_id=m.id WHERE m.id=?1", params![id], |r| {
                let surface: String = r.get(0)?;
                Ok(crate::enrichment::Request { word_id:id, candidates:crate::enrichment::candidates(&surface),
                    surface,context:r.get(1)?,existing_definition:r.get(2)?,existing_example:r.get(3)? })
            })?)
        } else { None };
        tx.commit()?;
        Ok(request)
    }

    pub fn finish_enrichment(&self, request: &crate::enrichment::Request, response: &crate::enrichment::Response, now: i64) -> Result<()> {
        let tx = self.write_transaction()?;
        // A manual correction made while generation was running wins.
        let status: String = tx.query_row("SELECT status FROM enrichment_jobs WHERE marked_word_id=?1", params![request.word_id], |r| r.get(0))?;
        if status != "running" { return Ok(()); }
        // Never apply display text built against an older edit or seed version.
        let current: (String,String,String) = tx.query_row("SELECT surface,COALESCE(definition,''),COALESCE(example,'') FROM cards WHERE marked_word_id=?1",
            params![request.word_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if current != (request.surface.clone(),request.existing_definition.clone(),request.existing_example.clone()) {
            tx.execute("UPDATE enrichment_jobs SET status='pending',updated_at=?2 WHERE marked_word_id=?1",params![request.word_id,now])?;
            tx.commit()?;
            return Ok(());
        }
        crate::enrichment::validate(request, response)?;
        let c = &response.content;
        tx.execute("UPDATE cards SET
            definition=CASE WHEN COALESCE(trim(definition),'')='' THEN ?2 ELSE definition END,
            example=CASE WHEN COALESCE(trim(example),'')='' THEN ?3 ELSE example END,
            eligible=1,updated_at=?4 WHERE marked_word_id=?1",
            params![request.word_id,c.definition,c.example,now])?;
        tx.execute("INSERT INTO card_presentations(card_id,base_surface,base_definition,base_example,presentation_json,updated_at)
            SELECT id,surface,definition,example,?2,?3 FROM cards WHERE marked_word_id=?1
            ON CONFLICT(card_id) DO UPDATE SET base_surface=excluded.base_surface,base_definition=excluded.base_definition,
                base_example=excluded.base_example,presentation_json=excluded.presentation_json,updated_at=excluded.updated_at",
            params![request.word_id,serde_json::to_string(c.presentation.as_ref().expect("validated presentation"))?,now])?;
        let previous: String = tx.query_row("SELECT result_json FROM enrichment_jobs WHERE marked_word_id=?1",params![request.word_id],|r|r.get(0))?;
        let mut provenance = crate::enrichment::provenance(request,response);
        if previous!="{}" { provenance["previous"] = serde_json::from_str(&previous)?; }
        tx.execute("UPDATE enrichment_jobs SET status='ready',error='',updated_at=?2,result_json=?3 WHERE marked_word_id=?1",
            params![request.word_id, now, serde_json::to_string(&provenance)?])?;
        tx.commit()?;
        Ok(())
    }

    pub fn fail_enrichment(&self, id: i64, error: &str, now: i64) -> Result<()> {
        self.conn.execute("UPDATE enrichment_jobs SET status='failed',error=?2,updated_at=?3 WHERE marked_word_id=?1 AND status='running'",
            params![id,error,now])?;
        Ok(())
    }

    pub fn retry_enrichment(&self, surface: &str, now: i64) -> Result<()> {
        self.queue_missing_content(now)?;
        self.conn.execute("UPDATE enrichment_jobs SET status='pending',error='',updated_at=?2
            WHERE status='failed' AND marked_word_id IN (SELECT id FROM marked_words WHERE language='he' AND normalized=?1)",
            params![normalize_term(surface), now])?;
        Ok(())
    }

    pub fn word_content(&self, surface: &str) -> Result<(String,String)> {
        Ok(self.conn.query_row("SELECT COALESCE(c.definition,''),COALESCE(c.example,'') FROM cards c
            JOIN marked_words m ON m.id=c.marked_word_id WHERE m.language='he' AND m.normalized=?1",
            params![normalize_term(surface)], |r| Ok((r.get(0)?,r.get(1)?)))?)
    }

    pub fn card_presentation(&self, card_id: i64) -> Result<Option<crate::enrichment::Presentation>> {
        let raw: Option<String> = self.conn.query_row("SELECT p.presentation_json FROM card_presentations p
            JOIN cards c ON c.id=p.card_id WHERE c.id=?1 AND p.base_surface=c.surface
                AND p.base_definition=c.definition AND p.base_example=c.example",params![card_id],|r|r.get(0)).optional()?;
        raw.map(|s|serde_json::from_str(&s).map_err(Into::into)).transpose()
    }

    /// Mark a word in a story.  Re-marking the same normalized surface (with or
    /// without niqqud) in the same story is idempotent.  Unknown words are kept
    /// with a pending card rather than being given a fabricated definition.
    pub fn mark_word(
        &self,
        language: &str,
        surface: &str,
        story_id: &str,
        context: &str,
        now: i64,
    ) -> Result<()> {
        let language = normalize_language(language);
        let surface = surface.trim();
        if surface.is_empty() {
            bail!("cannot mark an empty word");
        }
        let normalized = normalize_term(surface);
        if normalized.is_empty() {
            bail!("word {surface:?} has no letters to normalize");
        }
        let story_id = story_id.trim();

        let tx = self.write_transaction()?;
        let lexeme = find_lexeme(&tx, &language, &normalized)?;
        let lexeme_id = lexeme.as_ref().map(|item| item.id.clone());
        let definition = lexeme
            .as_ref()
            .and_then(|item| item.definition.clone());
        let example = lexeme.as_ref().and_then(|item| item.example.clone());

        let marked_id: i64 = tx.query_row(
            "INSERT INTO marked_words
                (language, surface, normalized, story_id, context, lexeme_id,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
              ON CONFLICT(language, normalized) DO UPDATE SET
                surface = excluded.surface,
                context = CASE
                    WHEN excluded.context <> '' THEN excluded.context
                    ELSE marked_words.context
                END,
                lexeme_id = COALESCE(excluded.lexeme_id, marked_words.lexeme_id),
                updated_at = excluded.updated_at
             RETURNING id",
            params![language, surface, normalized, story_id, context, lexeme_id, now],
            |row| row.get(0),
        )?;

        tx.execute("INSERT INTO word_occurrences(marked_word_id,story_id,context,encountered_at)
            VALUES(?1,?2,?3,?4) ON CONFLICT(marked_word_id,story_id,context)
            DO UPDATE SET encountered_at=excluded.encountered_at",
            params![marked_id,story_id,context,now])?;

        let existing_card: Option<(i64, Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT id, definition, example FROM cards WHERE marked_word_id = ?1",
                params![marked_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;

        let (final_definition, final_example) = if let Some((_, old_definition, old_example)) =
            existing_card.as_ref()
        {
            (
                definition.clone().or_else(|| old_definition.clone()),
                example.clone().or_else(|| old_example.clone()),
            )
        } else {
            (definition.clone(), example.clone())
        };
        let eligible = definition_is_hebrew(final_definition.as_deref());

        if let Some((card_id, _, _)) = existing_card {
            tx.execute(
                "UPDATE cards SET
                    language = ?2,
                    surface = ?3,
                    normalized = ?4,
                    definition = ?5,
                    example = ?6,
                    lexeme_id = COALESCE(?7, lexeme_id),
                    eligible = ?8,
                    updated_at = ?9
                 WHERE id = ?1",
                params![
                    card_id,
                    language,
                    surface,
                    normalized,
                    final_definition,
                    final_example,
                    lexeme_id,
                    eligible as i64,
                    now
                ],
            )?;
            ensure_srs(&tx, card_id, now)?;
        } else {
            let raw = serde_json::to_string(&serde_json::json!({
                "markedWordId": marked_id,
                "storyId": story_id,
                "normalized": normalized,
            }))?;
            let card_id = tx.query_row(
                "INSERT INTO cards (
                    language, surface, normalized, definition, example, context,
                    source, source_ref, marked_word_id, lexeme_id, eligible,
                    raw_json, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'marked', ?7, ?8, ?9, ?10, ?11, ?12, ?12)
                 RETURNING id",
                params![
                    language,
                    surface,
                    normalized,
                    final_definition,
                    final_example,
                    context,
                    format!("marked:{marked_id}"),
                    marked_id,
                    lexeme_id,
                    eligible as i64,
                    raw,
                    now
                ],
                |row| row.get(0),
            )?;
            ensure_srs(&tx, card_id, now)?;
        }

        tx.commit()?;
        self.queue_missing_content(now)?;
        Ok(())
    }

    /// Create or update a user-authored definition and immediately promote all
    /// matching pending marked words.  Both definition and example must be
    /// non-empty.  User definitions take precedence over seeded ones.
    pub fn save_definition(
        &self,
        language: &str,
        surface: &str,
        definition: &str,
        example: &str,
        now: i64,
    ) -> Result<()> {
        let language = normalize_language(language);
        let surface = surface.trim();
        let definition = definition.trim();
        let example = example.trim();
        if surface.is_empty() {
            bail!("cannot save a definition for an empty word");
        }
        if definition.is_empty() {
            bail!("definition must not be empty");
        }
        if example.is_empty() {
            bail!("example must not be empty");
        }
        let normalized = normalize_term(surface);
        if normalized.is_empty() {
            bail!("word {surface:?} has no letters to normalize");
        }

        let tx = self.write_transaction()?;
        let lexeme = find_lexeme(&tx, &language, &normalized)?;

        let lexeme_id = if let Some(existing) = lexeme {
            tx.execute(
                "UPDATE lexemes SET
                    definition = ?2,
                    example = ?3,
                    source = 'user',
                    updated_at = ?4
                 WHERE id = ?1",
                params![existing.id, definition, example, now],
            )?;
            existing.id
        } else {
            let id = format!("user:{language}:{normalized}");
            let forms_json = serde_json::to_string(&vec![surface])?;
            let raw = serde_json::to_string(&serde_json::json!({
                "id": id,
                "language": language,
                "lemma": surface,
                "forms": [surface],
                "definition": definition,
                "example": example,
                "source": "user",
            }))?;
            tx.execute(
                "INSERT INTO lexemes (
                    id, language, lemma, normalized, forms_json, level, topic,
                    part_of_speech, definition, example, source, metadata_json,
                    sort_order, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, '', '', '', ?6, ?7, 'user', ?8, 0, ?9, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    definition = excluded.definition,
                    example = excluded.example,
                    source = 'user',
                    updated_at = excluded.updated_at",
                params![id, language, surface, normalized, forms_json, definition, example, raw, now],
            )?;
            id
        };

        // Make sure the exact surface is lookupable even when the lexeme was
        // originally created for a different inflected form.
        tx.execute(
            "INSERT OR IGNORE INTO lexeme_forms (lexeme_id, form, normalized, ordinal)
             VALUES (?1, ?2, ?3, 0)",
            params![lexeme_id, surface, normalized],
        )?;

        let eligible = contains_hebrew(definition) as i64;

        tx.execute(
            "UPDATE marked_words SET
                lexeme_id = ?3,
                updated_at = ?4
             WHERE language = ?1
               AND (normalized = ?2 OR lexeme_id = ?3)",
            params![language, normalized, lexeme_id, now],
        )?;

        // User definitions are authoritative for every marked occurrence of
        // the word, not only the story that was open in the UI.  Imported
        // pending cards with the same normalized surface are enriched too.
        tx.execute(
            "UPDATE cards SET
                definition = ?3,
                example = ?4,
                lexeme_id = ?2,
                eligible = ?5,
                updated_at = ?6
             WHERE (
                    (language = ?1 AND normalized = ?7)
                    OR marked_word_id IN (
                        SELECT id FROM marked_words
                        WHERE language = ?1 AND (normalized = ?7 OR lexeme_id = ?2)
                    )
               )
               AND (
                    source = 'anki'
                    OR marked_word_id IS NOT NULL
                    OR lexeme_id = ?2
               )",
            params![
                language,
                lexeme_id,
                definition,
                example,
                eligible,
                now,
                normalized
            ],
        )?;

        tx.execute(
            "INSERT OR IGNORE INTO srs_state
                (card_id, state, learning_step, due, interval_days, ease, reps,
                 lapses, last_review, updated_at)
             SELECT id, 'new', 0, ?3, 0, 2.5, 0, 0, NULL, ?3
             FROM cards
             WHERE eligible = 1
               AND (
                    (language = ?1 AND normalized = ?2)
                    OR marked_word_id IN (
                        SELECT id FROM marked_words
                        WHERE language = ?1 AND (normalized = ?2 OR lexeme_id = ?4)
                    )
               )
               AND (source = 'anki' OR marked_word_id IS NOT NULL OR lexeme_id = ?4)",
            params![language, normalized, now, lexeme_id],
        )?;

        tx.execute("UPDATE enrichment_jobs SET status='ready',error='',updated_at=?3
            WHERE marked_word_id IN (SELECT id FROM marked_words WHERE language=?1 AND normalized=?2)",
            params![language, normalized, now])?;
        tx.commit()?;
        self.queue_missing_content(now)?;
        Ok(())
    }

    /// Cards currently due, limited and ordered by due time then id.  Only
    /// cards whose definition is genuinely Hebrew are returned; pending
    /// unknown words are never shown with invented content.
    pub fn due_cards(&self, now: i64, limit: usize) -> Result<Vec<ReviewCard>> {
        let mut statement = self.conn.prepare(
            "SELECT c.id, c.language, c.surface, c.definition, c.example, c.context
             FROM cards c
             LEFT JOIN srs_state s ON s.card_id = c.id
              WHERE c.eligible = 1
                AND c.marked_word_id IS NOT NULL
               AND c.definition IS NOT NULL
               AND trim(c.definition) <> ''
               AND COALESCE(s.due, 0) <= ?1
             ORDER BY COALESCE(s.due, 0) ASC, c.id ASC
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![now, limit as i64], |row| {
            Ok(ReviewCard {
                id: row.get(0)?,
                language: row.get(1)?,
                surface: row.get(2)?,
                definition: row.get(3)?,
                example: row.get(4)?,
                context: row.get(5)?,
                presentation: None,
            })
        })?;
        let mut cards = collect_rows(rows)?;
        for card in &mut cards { card.presentation = self.card_presentation(card.id)?; }
        // The SQL already requires eligible=1.  Re-check in Rust so a hand
        // edited/imported non-Hebrew definition can never leak through.
        Ok(cards
            .into_iter()
            .filter(|card| definition_is_hebrew(card.definition.as_deref()))
            .collect())
    }

    /// Preview the exact seconds offsets that `rate` would produce for all four
    /// ratings, without mutating state.
    pub fn preview_intervals(&self, card_id: i64, now: i64) -> Result<[i64; 4]> {
        let state = load_srs(&self.conn, card_id, now)?;
        Ok(scheduler::preview(&state, now))
    }

    /// Apply a rating atomically: one review-log row plus one state update.
    pub fn rate(&self, card_id: i64, rating: Rating, now: i64) -> Result<()> {
        let tx = self.write_transaction()?;
        let card: Option<(i64, Option<String>)> = tx
            .query_row(
                "SELECT eligible, definition FROM cards WHERE id = ?1",
                params![card_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (eligible, definition) = card
            .ok_or_else(|| anyhow!("card {card_id} does not exist"))?;
        if eligible == 0 || !definition_is_hebrew(definition.as_deref()) {
            bail!("card {card_id} is pending enrichment and cannot be reviewed");
        }

        let previous = load_srs(&tx, card_id, now)?;
        let next = scheduler::review(&previous, rating, now);

        tx.execute(
            "INSERT INTO srs_state (
                card_id, state, learning_step, due, interval_days, ease, reps,
                lapses, last_review, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(card_id) DO UPDATE SET
                state = excluded.state,
                learning_step = excluded.learning_step,
                due = excluded.due,
                interval_days = excluded.interval_days,
                ease = excluded.ease,
                reps = excluded.reps,
                lapses = excluded.lapses,
                last_review = excluded.last_review,
                updated_at = excluded.updated_at",
            params![
                card_id,
                next.state.as_str(),
                next.learning_step,
                next.due,
                next.interval_days,
                next.ease,
                next.reps,
                next.lapses,
                next.last_review,
                now
            ],
        )?;

        tx.execute(
            "INSERT INTO review_log (
                card_id, rating, reviewed_at, previous_state, new_state,
                previous_due, due, previous_interval_days, interval_days,
                previous_ease, ease, reps, lapses
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                card_id,
                rating.as_str(),
                now,
                previous.state.as_str(),
                next.state.as_str(),
                previous.due,
                next.due,
                previous.interval_days,
                next.interval_days,
                previous.ease,
                next.ease,
                next.reps,
                next.lapses
            ],
        )?;

        tx.execute(
            "UPDATE cards SET updated_at = ?2 WHERE id = ?1",
            params![card_id, now],
        )?;

        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Sessions and settings
    // ------------------------------------------------------------------

    pub fn sessions(&self) -> Result<Vec<StudySession>> {
        let mut statement = self.conn.prepare(
            "SELECT id, hour, minute, duration_minutes, enabled
             FROM study_sessions
             ORDER BY hour ASC, minute ASC, id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(StudySession {
                id: row.get(0)?,
                hour: row.get::<_, i64>(1)?.clamp(0, 23) as u32,
                minute: row.get::<_, i64>(2)?.clamp(0, 59) as u32,
                duration_minutes: row.get::<_, i64>(3)?.max(0) as u32,
                enabled: row.get::<_, i64>(4)? != 0,
            })
        })?;
        collect_rows(rows)
    }

    pub fn add_session(&self, hour: u32, minute: u32, duration_minutes: u32) -> Result<()> {
        if hour > 23 {
            bail!("hour must be between 0 and 23");
        }
        if minute > 59 {
            bail!("minute must be between 0 and 59");
        }
        if !(1..=240).contains(&duration_minutes) { bail!("session length must be 1–240 minutes"); }
        if self.conn.query_row("SELECT EXISTS(SELECT 1 FROM study_sessions WHERE hour=?1 AND minute=?2)",
            params![hour,minute], |r| r.get::<_,bool>(0))? { bail!("A session already exists at this time"); }
        let now = now_unix();
        self.conn.execute(
            "INSERT INTO study_sessions
                (hour, minute, duration_minutes, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?4)",
            params![hour as i64, minute as i64, duration_minutes as i64, now],
        )?;
        Ok(())
    }

    pub fn remove_session(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM study_sessions WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        if key.trim().is_empty() {
            bail!("setting key must not be empty");
        }
        let now = now_unix();
        self.conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at = excluded.updated_at",
            params![key, value, now],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Stats
    // ------------------------------------------------------------------

    pub fn stats(&self, now: i64) -> Result<Stats> {
        let marked: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT language || char(31) || normalized) FROM marked_words",
            [],
            |row| row.get(0),
        )?;

        let due: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM cards c
             LEFT JOIN srs_state s ON s.card_id = c.id
             WHERE c.eligible = 1
               AND c.marked_word_id IS NOT NULL
               AND c.definition IS NOT NULL
               AND trim(c.definition) <> ''
               AND COALESCE(s.due, 0) <= ?1",
            params![now],
            |row| row.get(0),
        )?;

        // Distinct words (rather than card-per-story occurrences) that have
        // been graded at least once, including imported cards.
        let learned: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT c.language || char(31) || c.normalized)
             FROM cards c
             JOIN srs_state s ON s.card_id = c.id
             WHERE s.reps > 0",
            [],
            |row| row.get(0),
        )?;

        // Words still waiting for a real Hebrew definition, whether they were
        // marked in the reader or imported from another application.
        let pending: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT c.language || char(31) || c.normalized)
             FROM cards c
              WHERE c.eligible = 0 AND c.marked_word_id IS NOT NULL AND trim(c.surface) <> ''",
            [],
            |row| row.get(0),
        )?;

        Ok(Stats {
            marked: marked.max(0) as usize,
            due: due.max(0) as usize,
            learned: learned.max(0) as usize,
            pending: pending.max(0) as usize,
        })
    }
}

// ----------------------------------------------------------------------
// Internal helpers
// ----------------------------------------------------------------------

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

fn normalize_language(language: &str) -> String {
    language.trim().to_ascii_lowercase().replace('_', "-")
}

/// Normalize a Hebrew surface for matching/deduplication: strip niqqud and
/// cantillation, bidi controls and punctuation, collapse whitespace, and
/// lowercase Latin letters.  Hebrew final forms are intentionally preserved.
pub(crate) fn normalize_term(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut pending_space = false;

    for original in input.chars() {
        let code = original as u32;
        // Hebrew points/cantillation and direction marks.
        if (0x0591..=0x05C7).contains(&code)
            || (0x200E..=0x200F).contains(&code)
            || (0x202A..=0x202E).contains(&code)
            || (0x2066..=0x2069).contains(&code)
        {
            continue;
        }

        let ch = if original == '\u{05BE}' {
            '-' // maqaf behaves like a hyphen
        } else if original == '\u{2019}' || original == '\u{2018}' {
            '\''
        } else {
            original
        };

        if ch.is_alphanumeric() || ch == '\'' || ch == '-' {
            if pending_space && !output.is_empty() {
                output.push(' ');
            }
            pending_space = false;
            for lower in ch.to_lowercase() {
                output.push(lower);
            }
        } else if ch.is_whitespace() {
            pending_space = true;
        }
    }

    output.trim().to_string()
}

/// True when a definition contains at least one real Hebrew letter.  A bare
/// transliteration, English gloss or empty string is not enough to make a card
/// reviewable.
pub(crate) fn contains_hebrew(text: &str) -> bool {
    text.chars().any(|ch| {
        let code = ch as u32;
        (0x05D0..=0x05EA).contains(&code) || (0xFB1D..=0xFB4F).contains(&code)
    })
}

fn definition_is_hebrew(definition: Option<&str>) -> bool {
    definition
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(contains_hebrew)
        .unwrap_or(false)
}

fn json_vec(raw: String) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn collect_rows<T>(rows: rusqlite::MappedRows<'_, impl FnMut(&Row<'_>) -> rusqlite::Result<T>>) -> Result<Vec<T>> {
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn ensure_language(conn: &Connection, language: &str, now: i64) -> Result<()> {
    let language = normalize_language(language);
    if language.is_empty() {
        return Ok(());
    }
    let direction = if language.starts_with("he") || language.starts_with("yi") {
        "rtl"
    } else {
        "ltr"
    };
    conn.execute(
        "INSERT OR IGNORE INTO languages
            (id, name, native_name, direction, metadata_json, created_at)
         VALUES (?1, ?2, '', ?3, '{}', ?4)",
        params![language, language, direction, now],
    )?;
    Ok(())
}

fn find_lexeme(conn: &Connection, language: &str, normalized: &str) -> Result<Option<LexemeMatch>> {
    let mut statement = conn.prepare(
        "SELECT l.id, l.definition, l.example
         FROM lexemes l
         LEFT JOIN lexeme_forms f ON f.lexeme_id = l.id
         WHERE l.language = ?1 AND (l.normalized = ?2 OR f.normalized = ?2)
         ORDER BY
            CASE WHEN l.source = 'user' THEN 0 ELSE 1 END,
            CASE WHEN l.normalized = ?2 THEN 0 ELSE 1 END,
            l.sort_order ASC,
            l.id ASC
         LIMIT 1",
    )?;
    let row = statement
        .query_row(params![language, normalized], |row| {
            let definition: String = row.get(1)?;
            let example: String = row.get(2)?;
            Ok(LexemeMatch {
                id: row.get(0)?,
                definition: if definition.trim().is_empty() {
                    None
                } else {
                    Some(definition.trim().to_string())
                },
                example: if example.trim().is_empty() {
                    None
                } else {
                    Some(example.trim().to_string())
                },
            })
        })
        .optional()?;
    Ok(row)
}

fn has_user_lexeme(conn: &Connection, language: &str, normalized: &str) -> Result<bool> {
    let found: i64 = conn.query_row(
        "SELECT EXISTS(
            SELECT 1
            FROM lexemes l
            LEFT JOIN lexeme_forms f ON f.lexeme_id = l.id
            WHERE l.language = ?1
              AND l.source = 'user'
              AND (l.normalized = ?2 OR f.normalized = ?2)
         )",
        params![language, normalized],
        |row| row.get(0),
    )?;
    Ok(found != 0)
}

fn promote_pending(
    conn: &Connection,
    language: &str,
    normalized: &str,
    lexeme_id: &str,
    definition: &str,
    example: &str,
    now: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE marked_words SET
            lexeme_id = ?3,
            updated_at = ?5
         WHERE language = ?1 AND normalized = ?2",
        params![language, normalized, lexeme_id, definition, now],
    )?;

    conn.execute(
        "UPDATE cards SET
            definition = ?3,
            example = ?4,
            lexeme_id = ?5,
            eligible = 1,
            updated_at = ?6
         WHERE eligible = 0
           AND (
                (language = ?1 AND normalized = ?2)
                OR marked_word_id IN (
                    SELECT id FROM marked_words
                    WHERE language = ?1 AND normalized = ?2
                )
           )",
        params![language, normalized, definition, example, lexeme_id, now],
    )?;

    conn.execute(
        "INSERT OR IGNORE INTO srs_state
            (card_id, state, learning_step, due, interval_days, ease, reps,
             lapses, last_review, updated_at)
         SELECT c.id, 'new', 0, ?4, 0, 2.5, 0, 0, NULL, ?4
         FROM cards c
         WHERE c.eligible = 1
           AND (
                (c.language = ?1 AND c.normalized = ?2)
                OR c.marked_word_id IN (
                    SELECT id FROM marked_words
                    WHERE language = ?1 AND normalized = ?2
                )
           )",
        params![language, normalized, lexeme_id, now],
    )?;

    Ok(())
}

fn ensure_srs(conn: &Connection, card_id: i64, now: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO srs_state
            (card_id, state, learning_step, due, interval_days, ease, reps,
             lapses, last_review, updated_at)
         VALUES (?1, 'new', 0, ?2, 0, 2.5, 0, 0, NULL, ?2)",
        params![card_id, now],
    )?;
    Ok(())
}

fn load_srs(conn: &Connection, card_id: i64, now: i64) -> Result<SrsState> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT id FROM cards WHERE id = ?1",
            params![card_id],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        bail!("card {card_id} does not exist");
    }

    let row = conn
        .query_row(
            "SELECT state, learning_step, due, interval_days, ease, reps, lapses,
                    last_review
             FROM srs_state WHERE card_id = ?1",
            params![card_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, f64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()?;

    Ok(match row {
        Some((state, step, due, interval_days, ease, reps, lapses, last_review)) => SrsState {
            state: CardState::from_db(&state),
            learning_step: step,
            due,
            interval_days,
            ease,
            reps,
            lapses,
            last_review,
        },
        None => SrsState::initial(now),
    })
}

pub(crate) fn parse_collection<T>(raw: &str, keys: &[&str]) -> Result<Vec<T>>
where
    T: DeserializeOwned,
{    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(raw).context("parsing content JSON")?;
    let array = if value.is_array() {
        value
    } else if value.is_object() {
        let found = keys
            .iter()
            .find_map(|key| value.get(*key).and_then(Value::as_array).cloned())
            .or_else(|| value.as_object().and_then(|map| {
                map.values().find(|entry| entry.is_array()).and_then(Value::as_array).cloned()
            }))
            .ok_or_else(|| anyhow!("content JSON object does not contain an array"))?;
        Value::Array(found)
    } else {
        bail!("content JSON must be an array or object");
    };

    serde_json::from_value(array).context("deserializing content entries")
}

#[cfg(test)]
mod tests {
    #[test]
    fn quiz_surface_repair_keeps_card_ids_schedules_and_raw_fields() {
        let store = super::Store::memory().unwrap();
        store.conn.execute("INSERT INTO notes(id,fields_json) VALUES('quiz',?1)",
            super::params![r#"{"Words":"חַיָּב מה המשמעויות?","WordNoNikkud":"חייב"}"#]).unwrap();
        store.conn.execute("INSERT INTO cards(note_id,source,surface,normalized) VALUES('quiz','anki','חַיָּב מה המשמעויות?','חיב מה המשמעויות')",[]).unwrap();
        store.mark_word("he","חַיָּב מה המשמעויות?","","",1000).unwrap();
        let id: i64 = store.conn.query_row("SELECT id FROM cards WHERE marked_word_id IS NOT NULL",[],|r|r.get(0)).unwrap();
        store.repair_quiz_surfaces().unwrap();
        store.repair_quiz_surfaces().unwrap();
        assert_eq!(store.marked_words().unwrap()[0].surface,"חייב");
        let (surface,due): (String,i64) = store.conn.query_row("SELECT c.surface,s.due FROM cards c JOIN srs_state s ON s.card_id=c.id WHERE c.id=?1",
            super::params![id],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(surface,"חייב");
        assert_eq!(due,1000);
        let raw: String = store.conn.query_row("SELECT fields_json FROM notes WHERE id='quiz'",[],|r|r.get(0)).unwrap();
        assert!(raw.contains("מה המשמעויות"));
    }

    #[test]
    fn enrichment_is_deduplicated_cached_and_preserves_review_history() {
        use crate::enrichment::Response;
        let store = super::Store::memory().unwrap();
        store.mark_word("he", "הופיעה", "s1", "פתאום הופיעה אישה.", 1000).unwrap();
        store.mark_word("he", "הופיעה", "s2", "הופיעה הודעה חדשה.", 1001).unwrap();
        let request = store.claim_enrichment(1002).unwrap().unwrap();
        assert!(store.claim_enrichment(1003).unwrap().is_none());
        let response: Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).unwrap();
        let before: String = store.conn.query_row("SELECT json_object('due',due,'reps',reps,'state',state) FROM srs_state",[],|r|r.get(0)).unwrap();
        store.finish_enrichment(&request,&response,1004).unwrap();
        let after: String = store.conn.query_row("SELECT json_object('due',due,'reps',reps,'state',state) FROM srs_state",[],|r|r.get(0)).unwrap();
        assert_eq!(before,after);
        let card = store.due_cards(1010,8).unwrap().remove(0);
        store.rate(card.id,super::Rating::Good,1011).unwrap();
        let due: i64 = store.conn.query_row("SELECT due FROM srs_state",[],|r|r.get(0)).unwrap();
        store.mark_word("he","הופיעה","s3","הופיעה שוב",1012).unwrap();
        assert!(store.claim_enrichment(1013).unwrap().is_none());
        assert_eq!(store.word_content("הופיעה").unwrap().0,response.content.definition);
        assert_eq!(store.conn.query_row("SELECT due FROM srs_state",[],|r|r.get::<_,i64>(0)).unwrap(),due);
        assert_eq!(store.conn.query_row("SELECT count(*) FROM review_log",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(store.marked_words().unwrap()[0].enrichment_status,"ready");
        let cached = store.card_presentation(card.id).unwrap().unwrap();
        assert_eq!(cached.surface,"הוֹפִיעָה");
        store.save_definition("he","הופיעה","נראתה פתאום במקום","לפתע הופיעה אישה.",1014).unwrap();
        assert!(store.card_presentation(card.id).unwrap().is_none(),"Old niqqud must not survive a text correction");
        let refresh = store.claim_enrichment(1015).unwrap().unwrap();
        assert_eq!(refresh.existing_definition,"נראתה פתאום במקום");
        assert_eq!(store.conn.query_row("SELECT due FROM srs_state",[],|r|r.get::<_,i64>(0)).unwrap(),due);
    }

    #[test]
    fn failed_jobs_wait_for_retry_and_manual_edits_win_in_flight() {
        use crate::enrichment::{Content, Response};
        let store = super::Store::memory().unwrap();
        store.mark_word("he","חייב","","",1000).unwrap();
        let r = store.claim_enrichment(1001).unwrap().unwrap();
        store.fail_enrichment(r.word_id,"Offline",1002).unwrap();
        store.queue_missing_content(1003).unwrap();
        assert!(store.claim_enrichment(1004).unwrap().is_none());
        store.retry_enrichment("חייב",1005).unwrap();
        let r = store.claim_enrichment(1006).unwrap().unwrap();
        store.save_definition("he","חייב","צריך לעשות דבר מסוים","אני חייב לצאת עכשיו.",1007).unwrap();
        let response = Response { content:Content { lemma:"חייב".into(),definition:"אדם שצריך לשלם חוב".into(),example:"הוא חייב לבנק כסף.".into(),source_id:None,presentation:None },session_id:None,model:"openai/gpt-6-luna".into() };
        store.finish_enrichment(&r,&response,1008).unwrap();
        assert_eq!(store.word_content("חייב").unwrap().0,"צריך לעשות דבר מסוים");
        let fresh = store.claim_enrichment(1009).unwrap().unwrap();
        assert_eq!(fresh.existing_definition,"צריך לעשות דבר מסוים");
    }

    #[test]
    fn interrupted_jobs_recover_after_lease_and_missing_example_is_completed() {
        let store = super::Store::memory().unwrap();
        store.mark_word("he","תקציב","","",1000).unwrap();
        store.conn.execute("UPDATE cards SET definition='סכום כסף למטרה מסוימת',eligible=1",[]).unwrap();
        let r = store.claim_enrichment(1001).unwrap().unwrap();
        assert_eq!(r.existing_definition,"סכום כסף למטרה מסוימת");
        assert!(r.existing_example.is_empty());
        assert!(!r.candidates.is_empty());
        store.recover_enrichment(1100).unwrap();
        assert!(store.claim_enrichment(1101).unwrap().is_none());
        store.recover_enrichment(1300).unwrap();
        assert!(store.claim_enrichment(1301).unwrap().is_some());
    }

    use super::*;
    use std::fs;

    const LEXICON: &str = r#"[
        {
            "id": "lex-shalom",
            "language": "he",
            "lemma": "שָׁלוֹם",
            "forms": ["שלומות"],
            "level": "A1",
            "topic": "greetings",
            "partOfSpeech": "noun",
            "definition": "שלום, ברכה",
            "example": "שלום, מה שלומך?",
            "source": "seed"
        }
    ]"#;

    const STORIES: &str = r#"[
        {
            "id": "story-1",
            "language": "he",
            "level": "A1",
            "topic": "greetings",
            "title": "בוקר טוב",
            "summary": "סיפור קצר",
            "paragraphs": ["שלום, מה שלומך?"],
            "targetWords": ["שלום"],
            "estimatedMinutes": 3
        }
    ]"#;

    fn seeded() -> Store {
        let store = Store::memory().unwrap();
        store.seed_content(STORIES, LEXICON).unwrap();
        store
    }

    fn due_card(store: &Store, now: i64) -> ReviewCard {
        store.due_cards(now, 10).unwrap().into_iter().next().unwrap()
    }

    #[test]
    fn seed_and_read_content() {
        let store = seeded();
        let stories = store.stories().unwrap();
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].target_words, vec!["שלום"]);
        assert_eq!(stories[0].estimated_minutes, 3);
        let lexicon = store.lexicon().unwrap();
        assert_eq!(lexicon.len(), 1);
        assert_eq!(lexicon[0].part_of_speech, "noun");
        assert_eq!(lexicon[0].forms, vec!["שָׁלוֹם", "שלומות"]);
    }

    #[test]
    fn seed_is_idempotent_and_does_not_duplicate() {
        let store = seeded();
        store.seed_content("[]", LEXICON).unwrap();
        store.seed_content(STORIES, "[]").unwrap();
        assert_eq!(store.stories().unwrap().len(), 1);
        assert_eq!(store.lexicon().unwrap().len(), 1);
    }

    #[test]
    fn corrected_seed_refreshes_card_without_rescheduling_or_overwriting_personal_text() {
        let store = seeded();
        let now = 1_700_000_000;
        store.mark_word("he", "שלום", "story-1", "שלום", now).unwrap();
        let card = due_card(&store, now);
        store.rate(card.id, Rating::Easy, now).unwrap();
        let before = load_srs(&store.conn, card.id, now).unwrap();
        let corrected = LEXICON.replace("שלום, ברכה", "ברכה שאומרים כשנפגשים");
        store.seed_content("[]", &corrected).unwrap();
        let after = load_srs(&store.conn, card.id, now).unwrap();
        assert_eq!(before.due, after.due);
        assert_eq!(before.reps, after.reps);
        assert_eq!(before.interval_days, after.interval_days);
        assert_eq!(due_card(&store, after.due).definition.as_deref(), Some("ברכה שאומרים כשנפגשים"));
        store.save_definition("he", "שלום", "ההסבר האישי שלי", "שלום לך", now + 1).unwrap();
        store.seed_content("[]", &corrected).unwrap();
        assert_eq!(due_card(&store, after.due).definition.as_deref(), Some("ההסבר האישי שלי"));
        assert_eq!(load_srs(&store.conn, card.id, now).unwrap().due, before.due);
    }

    #[test]
    fn marking_normalizes_niqqud_and_is_idempotent() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "שָׁלוֹם", "story-1", "שלום, מה שלומך?", now)
            .unwrap();
        store
            .mark_word("he", "שלום", "story-1", "different context", now + 5)
            .unwrap();

        assert_eq!(store.marked_words().unwrap().len(), 1);
        assert!(store.marked_words().unwrap()[0].ready);
        assert_eq!(store.stats(now + 5).unwrap().marked, 1);

        let card = due_card(&store, now + 5);
        assert_eq!(card.surface, "שלום");
        assert_eq!(card.definition.as_deref(), Some("שלום, ברכה"));
        assert_eq!(store.due_cards(now + 5, 10).unwrap().len(), 1);
    }

    #[test]
    fn unknown_word_stays_pending_until_definition_arrives() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "חֲלוֹם", "story-1", "חלום מתוק", now)
            .unwrap();

        assert!(store.due_cards(now, 10).unwrap().is_empty());
        let stats = store.stats(now).unwrap();
        assert_eq!(stats.marked, 1);
        assert_eq!(stats.pending, 1);
        assert_eq!(stats.due, 0);
        assert!(!store.marked_words().unwrap()[0].ready);

        // Rating a pending card is rejected.
        let card_id: i64 = store
            .conn
            .query_row("SELECT id FROM cards LIMIT 1", [], |row| row.get(0))
            .unwrap();
        assert!(store.rate(card_id, Rating::Good, now).is_err());
        assert_eq!(store.stats(now).unwrap().pending, 1);

        // A story-lexicon pass can enrich the pending word.
        store
            .seed_content(
                "[]",
                r#"[{"id":"lex-dream","language":"he","lemma":"חלום","definition":"חלום, חזון","example":"חלום מתוק","source":"story"}]"#,
            )
            .unwrap();

        assert!(store.due_cards(now, 10).unwrap().len() == 1);
        assert_eq!(store.stats(now).unwrap().pending, 0);
        assert!(store.marked_words().unwrap()[0].ready);
    }

    #[test]
    fn user_definition_promotes_pending_and_survives_reseed() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "חלום", "story-1", "חלום מתוק", now)
            .unwrap();
        store
            .save_definition("he", "חלום", "חלום, חזון", "חלום מתוק", now + 1)
            .unwrap();

        assert!(store.marked_words().unwrap()[0].ready);
        assert_eq!(store.due_cards(now + 1, 10).unwrap().len(), 1);
        assert_eq!(store.stats(now + 1).unwrap().pending, 0);

        // A later seed must not replace the user's text.
        store
            .seed_content(
                "[]",
                r#"[{"id":"lex-dream","language":"he","lemma":"חלום","definition":"הגדרה אחרת לגמרי","example":"דוגמה אחרת","source":"story"}]"#,
            )
            .unwrap();
        let lexicon = store.lexicon().unwrap();
        let user = lexicon.iter().find(|entry| entry.lemma == "חלום").unwrap();
        assert_eq!(user.definition, "חלום, חזון");
        assert_eq!(user.example, "חלום מתוק");
        assert_eq!(user.source, "user");
        assert_eq!(store.due_cards(now + 1, 10).unwrap()[0].definition.as_deref(), Some("חלום, חזון"));
    }

    #[test]
    fn save_definition_validates_text() {
        let store = seeded();
        assert!(store.save_definition("he", "חלום", "", "דוגמה", 1).is_err());
        assert!(store.save_definition("he", "חלום", "הגדרה", "  ", 1).is_err());
    }

    #[test]
    fn intervals_match_rate_and_are_deterministic() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "שלום", "story-1", "בוקר טוב", now)
            .unwrap();
        let card = due_card(&store, now);
        assert_eq!(
            store.preview_intervals(card.id, now).unwrap(),
            [60, 360, 600, 345_600]
        );

        store.rate(card.id, Rating::Good, now).unwrap();
        assert!(store.due_cards(now, 10).unwrap().is_empty());
        assert_eq!(store.due_cards(now + 600, 10).unwrap().len(), 1);
        assert_eq!(
            store.preview_intervals(card.id, now + 600).unwrap(),
            [60, 900, 86_400, 345_600]
        );

        store.rate(card.id, Rating::Good, now + 600).unwrap();
        assert_eq!(store.due_cards(now + 600, 10).unwrap().len(), 0);
        assert_eq!(
            store.due_cards(now + 600 + 86_400, 10).unwrap().len(),
            1
        );

        let log_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM review_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(log_count, 2);
    }

    #[test]
    fn rate_is_atomic_and_logs_every_review() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "שלום", "story-1", "בוקר טוב", now)
            .unwrap();
        let card = due_card(&store, now);
        store.rate(card.id, Rating::Easy, now).unwrap();

        let (state, interval, reps, lapses): (String, f64, i64, i64) = store
            .conn
            .query_row(
                "SELECT state, interval_days, reps, lapses FROM srs_state WHERE card_id = ?1",
                params![card.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(state, "review");
        assert_eq!(interval, 4.0);
        assert_eq!(reps, 1);
        assert_eq!(lapses, 0);

        let logged: (String, String) = store
            .conn
            .query_row(
                "SELECT rating, new_state FROM review_log WHERE card_id = ?1",
                params![card.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(logged, ("easy".to_string(), "review".to_string()));
        assert_eq!(store.stats(now).unwrap().learned, 1);
    }

    #[test]
    fn review_lapse_reenters_relearning() {
        let store = seeded();
        let now = 1_700_000_000;
        store
            .mark_word("he", "שלום", "story-1", "בוקר טוב", now)
            .unwrap();
        let card = due_card(&store, now);
        store.rate(card.id, Rating::Easy, now).unwrap();
        store
            .rate(card.id, Rating::Again, now + 4 * 86_400)
            .unwrap();

        let (state, lapses, interval): (String, i64, f64) = store
            .conn
            .query_row(
                "SELECT state, lapses, interval_days FROM srs_state WHERE card_id = ?1",
                params![card.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "relearning");
        assert_eq!(lapses, 1);
        assert_eq!(interval, 2.0);
        assert_eq!(
            store.preview_intervals(card.id, now + 4 * 86_400).unwrap(),
            [600, 600, 2 * 86_400, 3 * 86_400]
        );
    }

    #[test]
    fn persistence_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "ivrit-rune-test-{}-{}.sqlite",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_file(&path);

        let now = 1_700_000_000;
        {
            let store = Store::open(&path).unwrap();
            store.seed_content(STORIES, LEXICON).unwrap();
            store
                .mark_word("he", "שלום", "story-1", "בוקר טוב", now)
                .unwrap();
            store.set_setting("theme", "light").unwrap();
            store.add_session(8, 30, 25).unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.stories().unwrap()[0].id, "story-1");
            assert_eq!(store.setting("theme").unwrap().as_deref(), Some("light"));
            let sessions = store.sessions().unwrap();
            assert_eq!(sessions.len(), 1);
            assert_eq!((sessions[0].hour, sessions[0].minute), (8, 30));
            assert_eq!(sessions[0].duration_minutes, 25);
            assert!(sessions[0].enabled);
            assert_eq!(store.due_cards(now, 10).unwrap().len(), 1);
        }

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn settings_and_sessions_are_managed() {
        let store = Store::memory().unwrap();
        assert_eq!(store.setting("missing").unwrap(), None);
        store.set_setting("daily_goal", "20").unwrap();
        store.set_setting("daily_goal", "30").unwrap();
        assert_eq!(store.setting("daily_goal").unwrap().as_deref(), Some("30"));

        store.add_session(7, 15, 10).unwrap();
        store.add_session(21, 0, 45).unwrap();
        let sessions = store.sessions().unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(store.add_session(24, 0, 10).is_err());
        store.remove_session(sessions[0].id).unwrap();
        assert_eq!(store.sessions().unwrap().len(), 1);
    }

    #[test]
    fn save_definition_promotes_imported_pending_cards_too() {
        let store = Store::memory().unwrap();
        let now = 1_700_000_000;
        store
            .conn
            .execute(
                "INSERT INTO cards
                    (language, surface, normalized, definition, source, source_ref,
                     eligible, created_at, updated_at)
                 VALUES ('he', 'חלום', 'חלום', '', 'anki', 'pkg:card:1', 0, ?1, ?1)",
                params![now],
            )
            .unwrap();
        // An imported source is a baseline, not an automatic review assignment.
        assert_eq!(store.stats(now).unwrap().pending, 0);
        store.mark_word("he", "חלום", "story-1", "חלום מתוק", now).unwrap();
        assert_eq!(store.stats(now).unwrap().pending, 1);
        store
            .save_definition("he", "חלום", "חלום, חזון", "חלום מתוק", now + 1)
            .unwrap();

        assert_eq!(store.stats(now + 1).unwrap().pending, 0);
        let cards = store.due_cards(now + 1, 10).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].definition.as_deref(), Some("חלום, חזון"));
        assert_eq!(store.conn.query_row("SELECT eligible FROM cards WHERE source='anki'", [], |r| r.get::<_,i64>(0)).unwrap(),1);
    }

    #[test]
    fn repeated_encounters_share_the_review_schedule() {
        let store = Store::memory().unwrap();
        let now = 1_700_000_000;
        store.mark_word("he", "שָׁלוֹם", "story-a", "שלום לך", now).unwrap();
        store.save_definition("he", "שלום", "ברכה כשפוגשים אדם", "אמרתי שלום לחבר", now).unwrap();
        let card = store.due_cards(now, 8).unwrap().remove(0);
        store.rate(card.id, Rating::Easy, now).unwrap();
        store.mark_word("he", "שלום", "story-b", "שלום לכם", now + 1).unwrap();
        assert_eq!(store.marked_words().unwrap().len(),1);
        assert!(store.due_cards(now + 1,8).unwrap().is_empty());
        assert_eq!(store.conn.query_row("SELECT COUNT(*) FROM word_occurrences",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }

    #[test]
    fn deck_browser_deduplicates_templates_and_requires_collection() {
        let store = Store::memory().unwrap();
        store.conn.execute("INSERT INTO decks(id,name,source) VALUES('d','Baseline','anki')",[]).unwrap();
        for id in 1..=2 {
            store.conn.execute("INSERT INTO cards(deck_id,language,surface,normalized,definition,example,source,source_ref,eligible)
                VALUES('d','he','שָׁלוֹם','שלום','ברכה כשפוגשים אדם','אמרתי שלום','anki',?1,1)",params![id.to_string()]).unwrap();
        }
        assert_eq!(store.deck_words("d","שלום",0).unwrap().len(),1);
        assert!(store.due_cards(100,8).unwrap().is_empty());
        assert_eq!(store.stats(100).unwrap().due,0);
        store.mark_word("he","שלום","","",100).unwrap();
        store.save_definition("he","שלום","ברכה כשפוגשים אדם","אמרתי שלום",100).unwrap();
        assert_eq!(store.due_cards(100,8).unwrap().len(),1);
        assert!(store.deck_words("d","",0).unwrap()[0].collected);
    }

    #[test]
    fn decks_and_marked_words_are_exposed() {
        let store = seeded();
        store
            .conn
            .execute(
                "INSERT INTO decks (id, name, source) VALUES ('d1', 'Basics', 'anki')",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO notes (id, deck_id, source, source_ref)
                 VALUES ('n1', 'd1', 'anki', 'n1')",
                [],
            )
            .unwrap();

        let decks = store.decks().unwrap();
        assert_eq!(decks.len(), 1);
        assert_eq!(decks[0].id, "d1");
        assert_eq!(decks[0].note_count, 1);

        store
            .mark_word("he", "חלום", "story-1", "חלום מתוק", 1)
            .unwrap();
        let words = store.marked_words().unwrap();
        assert_eq!(words[0].surface, "חלום");
        assert_eq!(words[0].context, "חלום מתוק");
        assert!(!words[0].ready);
    }
}
