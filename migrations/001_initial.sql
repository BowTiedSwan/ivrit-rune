-- Ivrit Rune backend schema (v1)
--
-- The schema is intentionally permissive: decks, note types, fields and
-- templates are stored as JSON so imports from other applications never lose
-- information.  The first-class tables (stories, lexemes, marked_words, cards)
-- cover the study experience; everything else is provenance or configuration.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS schema_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
INSERT OR IGNORE INTO schema_meta (key, value) VALUES ('schema_version', '1');

-- Languages are rows rather than enums so the UI can grow beyond Hebrew.
CREATE TABLE IF NOT EXISTS languages (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL DEFAULT '',
    native_name   TEXT NOT NULL DEFAULT '',
    direction     TEXT NOT NULL DEFAULT 'ltr',
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL DEFAULT 0
);

-- A deck is a container. Imported decks keep their original metadata_json.
CREATE TABLE IF NOT EXISTS decks (
    id            TEXT PRIMARY KEY,
    language      TEXT NOT NULL DEFAULT '',
    name          TEXT NOT NULL DEFAULT '',
    description   TEXT NOT NULL DEFAULT '',
    source        TEXT NOT NULL DEFAULT 'local',
    source_ref    TEXT,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL DEFAULT 0,
    updated_at    INTEGER NOT NULL DEFAULT 0
);

-- Note types carry arbitrary field and template definitions.  Nothing in the
-- backend interprets the JSON, which lets imported schemas round-trip.
CREATE TABLE IF NOT EXISTS note_types (
    id             TEXT PRIMARY KEY,
    deck_id        TEXT,
    language       TEXT NOT NULL DEFAULT '',
    name           TEXT NOT NULL DEFAULT '',
    fields_json    TEXT NOT NULL DEFAULT '[]',
    templates_json TEXT NOT NULL DEFAULT '[]',
    css            TEXT NOT NULL DEFAULT '',
    raw_json       TEXT NOT NULL DEFAULT '{}',
    source         TEXT NOT NULL DEFAULT 'local',
    source_ref     TEXT,
    created_at     INTEGER NOT NULL DEFAULT 0,
    updated_at     INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS templates (
    id              TEXT PRIMARY KEY,
    note_type_id    TEXT NOT NULL,
    name            TEXT NOT NULL DEFAULT '',
    ordinal         INTEGER NOT NULL DEFAULT 0,
    question_format TEXT NOT NULL DEFAULT '',
    answer_format   TEXT NOT NULL DEFAULT '',
    raw_json        TEXT NOT NULL DEFAULT '{}',
    FOREIGN KEY (note_type_id) REFERENCES note_types(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_templates_note_type
    ON templates(note_type_id, ordinal);

-- Notes keep the raw field blob alongside a name -> value JSON object.
CREATE TABLE IF NOT EXISTS notes (
    id           TEXT PRIMARY KEY,
    deck_id      TEXT,
    note_type_id TEXT,
    guid         TEXT,
    fields_json  TEXT NOT NULL DEFAULT '{}',
    tags_json    TEXT NOT NULL DEFAULT '[]',
    sfld         TEXT NOT NULL DEFAULT '',
    raw_json     TEXT NOT NULL DEFAULT '{}',
    source       TEXT NOT NULL DEFAULT 'local',
    source_ref   TEXT,
    created_at   INTEGER NOT NULL DEFAULT 0,
    updated_at   INTEGER NOT NULL DEFAULT 0,
    UNIQUE (source, source_ref),
    FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE SET NULL,
    FOREIGN KEY (note_type_id) REFERENCES note_types(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS idx_notes_deck ON notes(deck_id);
CREATE INDEX IF NOT EXISTS idx_notes_guid ON notes(guid);

-- Reading content; authorship and draft status are recorded in raw_json/source documentation.
CREATE TABLE IF NOT EXISTS stories (
    id                TEXT PRIMARY KEY,
    language          TEXT NOT NULL DEFAULT '',
    level             TEXT NOT NULL DEFAULT '',
    topic             TEXT NOT NULL DEFAULT '',
    title             TEXT NOT NULL DEFAULT '',
    summary           TEXT NOT NULL DEFAULT '',
    paragraphs_json   TEXT NOT NULL DEFAULT '[]',
    target_words_json TEXT NOT NULL DEFAULT '[]',
    estimated_minutes INTEGER NOT NULL DEFAULT 0,
    sort_order        INTEGER NOT NULL DEFAULT 0,
    raw_json          TEXT NOT NULL DEFAULT '{}',
    created_at        INTEGER NOT NULL DEFAULT 0,
    updated_at        INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_stories_language ON stories(language, sort_order);

-- Lexicon entries.  definitions/examples are deliberately nullable in the DB
-- representation but exposed as strings; callers must check whether a
-- definition is actually present (and Hebrew) before showing it.
CREATE TABLE IF NOT EXISTS lexemes (
    id               TEXT PRIMARY KEY,
    language         TEXT NOT NULL DEFAULT '',
    lemma            TEXT NOT NULL DEFAULT '',
    normalized       TEXT NOT NULL DEFAULT '',
    forms_json       TEXT NOT NULL DEFAULT '[]',
    level            TEXT NOT NULL DEFAULT '',
    topic            TEXT NOT NULL DEFAULT '',
    part_of_speech   TEXT NOT NULL DEFAULT '',
    definition       TEXT NOT NULL DEFAULT '',
    example          TEXT NOT NULL DEFAULT '',
    source           TEXT NOT NULL DEFAULT '',
    metadata_json    TEXT NOT NULL DEFAULT '{}',
    sort_order       INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL DEFAULT 0,
    updated_at       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_lexemes_lookup ON lexemes(language, normalized);

-- Normalized inflected forms make lookup (with or without niqqud) cheap.
CREATE TABLE IF NOT EXISTS lexeme_forms (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    lexeme_id  TEXT NOT NULL,
    form       TEXT NOT NULL,
    normalized TEXT NOT NULL,
    ordinal    INTEGER NOT NULL DEFAULT 0,
    UNIQUE (lexeme_id, normalized),
    FOREIGN KEY (lexeme_id) REFERENCES lexemes(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_lexeme_forms_normalized
    ON lexeme_forms(normalized);

-- A word highlighted by the reader.  Uniqueness is by normalized surface so
-- marking "שָׁלוֹם" twice (or once with niqqud) creates one record.
CREATE TABLE IF NOT EXISTS marked_words (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    language   TEXT NOT NULL,
    surface    TEXT NOT NULL,
    normalized TEXT NOT NULL,
    story_id   TEXT NOT NULL DEFAULT '',
    context    TEXT NOT NULL DEFAULT '',
    lexeme_id  TEXT,
    created_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    UNIQUE (language, normalized),
    FOREIGN KEY (lexeme_id) REFERENCES lexemes(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS idx_marked_words_story ON marked_words(story_id);
CREATE INDEX IF NOT EXISTS idx_marked_words_lookup ON marked_words(language, normalized);

-- One recall schedule per surface, with every encounter retained separately.
CREATE TABLE IF NOT EXISTS word_occurrences (
    id INTEGER PRIMARY KEY,
    marked_word_id INTEGER NOT NULL REFERENCES marked_words(id) ON DELETE CASCADE,
    story_id TEXT NOT NULL,
    context TEXT NOT NULL,
    encountered_at INTEGER NOT NULL,
    UNIQUE(marked_word_id,story_id,context)
);

-- Cards are the reviewable unit.  A marked word owns at most one card; imported
-- cards are identified by (source, source_ref) instead.
CREATE TABLE IF NOT EXISTS cards (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id          TEXT,
    note_id          TEXT,
    note_type_id     TEXT,
    template_id      TEXT,
    template_ordinal INTEGER NOT NULL DEFAULT 0,
    language         TEXT NOT NULL DEFAULT '',
    surface          TEXT NOT NULL DEFAULT '',
    normalized       TEXT NOT NULL DEFAULT '',
    definition       TEXT,
    example          TEXT,
    context          TEXT NOT NULL DEFAULT '',
    source           TEXT NOT NULL DEFAULT 'marked',
    source_ref       TEXT,
    marked_word_id   INTEGER,
    lexeme_id        TEXT,
    eligible         INTEGER NOT NULL DEFAULT 0 CHECK (eligible IN (0, 1)),
    raw_json         TEXT NOT NULL DEFAULT '{}',
    created_at       INTEGER NOT NULL DEFAULT 0,
    updated_at       INTEGER NOT NULL DEFAULT 0,
    UNIQUE (source, source_ref),
    FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE SET NULL,
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE SET NULL,
    FOREIGN KEY (note_type_id) REFERENCES note_types(id) ON DELETE SET NULL,
    FOREIGN KEY (template_id) REFERENCES templates(id) ON DELETE SET NULL,
    FOREIGN KEY (marked_word_id) REFERENCES marked_words(id) ON DELETE CASCADE,
    FOREIGN KEY (lexeme_id) REFERENCES lexemes(id) ON DELETE SET NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_cards_marked_word
    ON cards(marked_word_id) WHERE marked_word_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_cards_eligibility
    ON cards(eligible, language);
CREATE INDEX IF NOT EXISTS idx_cards_note ON cards(note_id);

-- Scheduler state.  This is an honest SM-2 variant with intraday learning and
-- relearning steps; it is not FSRS and does not claim byte-for-byte Anki parity.
CREATE TABLE IF NOT EXISTS srs_state (
    card_id        INTEGER PRIMARY KEY,
    state          TEXT NOT NULL DEFAULT 'new',
    learning_step  INTEGER NOT NULL DEFAULT 0,
    due            INTEGER NOT NULL DEFAULT 0,
    interval_days  REAL NOT NULL DEFAULT 0,
    ease           REAL NOT NULL DEFAULT 2.5,
    reps           INTEGER NOT NULL DEFAULT 0,
    lapses         INTEGER NOT NULL DEFAULT 0,
    last_review    INTEGER,
    updated_at     INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (card_id) REFERENCES cards(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_srs_due ON srs_state(due);

-- Append-only review history.  Every rating writes exactly one row in the same
-- transaction as the state update.
CREATE TABLE IF NOT EXISTS review_log (
    id                    INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id               INTEGER NOT NULL,
    rating                TEXT NOT NULL,
    reviewed_at           INTEGER NOT NULL,
    previous_state        TEXT NOT NULL,
    new_state             TEXT NOT NULL,
    previous_due          INTEGER,
    due                   INTEGER NOT NULL,
    previous_interval_days REAL,
    interval_days         REAL NOT NULL,
    previous_ease         REAL,
    ease                  REAL NOT NULL,
    reps                  INTEGER NOT NULL,
    lapses                INTEGER NOT NULL,
    FOREIGN KEY (card_id) REFERENCES cards(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_review_log_card ON review_log(card_id, reviewed_at);

-- Scheduled study windows (daily repetition).  Times are local wall-clock.
CREATE TABLE IF NOT EXISTS study_sessions (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    hour             INTEGER NOT NULL CHECK (hour >= 0 AND hour <= 23),
    minute           INTEGER NOT NULL CHECK (minute >= 0 AND minute <= 59),
    duration_minutes INTEGER NOT NULL DEFAULT 20 CHECK (duration_minutes >= 0),
    enabled          INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at       INTEGER NOT NULL DEFAULT 0,
    updated_at       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT 0
);

-- One background enrichment job per collected surface; successes are cached.
CREATE TABLE IF NOT EXISTS enrichment_jobs (
    marked_word_id INTEGER PRIMARY KEY REFERENCES marked_words(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','running','ready','failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    error TEXT NOT NULL DEFAULT '',
    result_json TEXT NOT NULL DEFAULT '{}'
);

-- Pointed display text is separate from authoritative definitions/provenance.
-- Exact base-text snapshots invalidate annotations after a correction/reseed.
CREATE TABLE IF NOT EXISTS card_presentations (
    card_id INTEGER PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
    base_surface TEXT NOT NULL,
    base_definition TEXT NOT NULL,
    base_example TEXT NOT NULL,
    presentation_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Media is stored inside the database (bounded by the importer) so imported
-- packages remain self-contained.  Provenance is always retained.
CREATE TABLE IF NOT EXISTS media (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    sha256        TEXT NOT NULL,
    filename      TEXT NOT NULL,
    mime          TEXT NOT NULL DEFAULT '',
    size          INTEGER NOT NULL DEFAULT 0,
    data          BLOB,
    archive_path  TEXT NOT NULL DEFAULT '',
    source        TEXT NOT NULL DEFAULT '',
    source_ref    TEXT,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL DEFAULT 0,
    UNIQUE (sha256, filename, source)
);
CREATE INDEX IF NOT EXISTS idx_media_source ON media(source);

-- References can point at a stored media row or at a missing target, which is
-- how broken links in imported packages are preserved rather than dropped.
CREATE TABLE IF NOT EXISTS media_refs (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id   INTEGER,
    owner_type TEXT NOT NULL DEFAULT '',
    owner_id   TEXT NOT NULL DEFAULT '',
    field      TEXT NOT NULL DEFAULT '',
    ordinal    INTEGER NOT NULL DEFAULT 0,
    target     TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL DEFAULT 0,
    UNIQUE (owner_type, owner_id, field, ordinal, target),
    FOREIGN KEY (media_id) REFERENCES media(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS idx_media_refs_owner ON media_refs(owner_type, owner_id);
CREATE INDEX IF NOT EXISTS idx_media_refs_media ON media_refs(media_id);

-- One row per imported package.  sha256 is the package identity.
CREATE TABLE IF NOT EXISTS import_sources (
    id            TEXT PRIMARY KEY,
    kind          TEXT NOT NULL DEFAULT 'apkg',
    path          TEXT NOT NULL DEFAULT '',
    sha256        TEXT NOT NULL UNIQUE,
    note_count    INTEGER NOT NULL DEFAULT 0,
    card_count    INTEGER NOT NULL DEFAULT 0,
    media_count   INTEGER NOT NULL DEFAULT 0,
    imported_at   INTEGER NOT NULL DEFAULT 0,
    metadata_json TEXT NOT NULL DEFAULT '{}'
);

-- Original SQLite schema of imported collections, for debugging and fidelity.
CREATE TABLE IF NOT EXISTS import_schema (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id   TEXT NOT NULL,
    object_type TEXT NOT NULL DEFAULT 'table',
    name        TEXT NOT NULL DEFAULT '',
    sql         TEXT NOT NULL DEFAULT '',
    UNIQUE (source_id, object_type, name),
    FOREIGN KEY (source_id) REFERENCES import_sources(id) ON DELETE CASCADE
);
