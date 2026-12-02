# Ivrit

A local-first **native macOS Hebrew-learning app**, built with [Rune](https://github.com/anomalyco/rune), Rust, SQLite and a small AppKit bridge.

Read a short Hebrew story, click unfamiliar words without leaving the text, then recall their meanings through simpler Hebrew definitions and example sentences. The interface is always dark.

## Open the app

```sh
open target/bundle/Ivrit.app
```

The right-edge **א** dock expands on hover. It can reopen reading, reviews and daily-session settings while the main window is hidden. Closing the study window keeps Ivrit running; **⌘Q** quits it completely.

### Learning flow

1. **Discover:** choose Ulpan Gimel, Dalet, Hei or Vav, then a topic. Start a focused read for the native background blur, or open a story directly. Minimizing, hiding or switching away dismisses the blur; its panels never intercept desktop clicks.
2. **Read:** click an unfamiliar word. It is saved locally with its paragraph context; its definition stays hidden while reading.
3. **My words:** use **Review … due** to review collected cards. Missing Hebrew definitions/examples are prepared in the background using your logged-in OpenCode and **GPT-6 Luna**, then cached locally. Progress and recoverable errors appear here; **Retry** resumes failed requests and **Edit** allows optional corrections.
4. **Review:** press Space or click to reveal the **fully pointed word, definition and example**. A smaller Hebrew line beneath the word identifies its part of speech; verbs include applicable tense, person, gender/number, binyan and pointed infinitive. Nouns/adjectives show applicable gender/number. Rating becomes available once preparation finishes. Rate with **Again / Hard / Good / Easy**, or keys **1–4**. After a batch of up to eight cards, continue studying or choose **Done for now**.
5. **Deck library:** browse imported Hebrew vocabulary, search it and collect selected entries. Importing a large deck does not enroll its thousands of template cards in your personal review queue.
6. **My rhythm:** add multiple daily sessions, choose session lengths, enable reminders, or pause for 30, 60, 90 or 120 minutes. All times follow the Mac's local timezone. **Esc** exits focus mode.

Reminders start disabled. Enabling them requests macOS notification permission. For background reviews, Ivrit waits until macOS accepts the notification request, then waits a full minute before opening the compact review window. Failed or timed-out submissions postpone the interruption. macOS Focus and notification settings can still suppress a visible banner. Scheduled reading sessions and background reminders require Ivrit to remain running; there is no login-item installer.

## Included learning material

- 64 original short Hebrew stories: eight topics × four levels × two stories per combination.
- Topics: everyday life, travel, relationships, family, Judaism, sports, technology and work.
- 420 lexicon records, including Hebrew definitions/examples for all 320 story-target slots. Some records share a lemma or cover different senses; these are not 420 distinct words.
- A bundled, attributed Hebrew WordNet source pool: **2,000 normalized headwords**, **2,668 headword/sense pairs**, **2,244 distinct candidate definition texts**. Candidates are checked in context before use; these are not 2,000 pre-reviewed cards. See [source acquisition and counts](research/definition-acquisition.md).
- Automatic on-demand definitions/examples through **`openai/gpt-6-luna`**, using OpenCode V2's existing OpenAI login. Ready cards work offline; preparing new missing content needs network/model access. No API key is stored in Ivrit. Only collected words are queued, never the full imported decks.
- Persistent pending/running/ready/failed jobs, cached successes, crash recovery, retry controls and optional local editing. See [connector workspace](generation/README.md).
- Niqqud/grammar is prepared for collected cards, including previously saved cards. Display text is cached separately from the original definition/example; corrections invalidate the display cache without changing review schedules. A revealed card updates automatically when its preparation completes.
- Temporary SQLite contention is retried during reviews and background preparation. A rating keeps its original answer/time and advances the card only after commit; completed generation responses stay in memory until saved, without repeating the model call. Idle preparation checks do not reserve the database writer.

Stories and the original lexicon are AI-authored, with the latest full reading/lexicon review and expansion performed directly by Astra Fast. On-demand content is model-checked by Luna; reused definitions retain Hebrew WordNet provenance. Levels and reading times are estimates. The collections are supplementary reading practice, not a complete ulpan syllabus. See [curriculum research](research/ulpan-curriculum.md), the generated [coverage and gap inventory](research/content-coverage.md), [content review](research/content-review.md), and [dictionary research](research/hebrew-dictionaries.md). Institutions differ: MILAH explicitly offers Vav, while Rothberg's current index lists five main levels ending at Hei despite retaining an older Vav page.

Old `advanced` preferences migrate to `hei`. Original story IDs preserve reading history. Corrections to seeded definitions refresh linked review cards without changing due dates or user-authored definitions.

### Downloaded Anki baselines

The local `decks/` folder contains genuine downloaded packages. See [deck research](research/anki-decks.md) and [the hash/count manifest](decks/manifest.json).

| Selected package | Notes | Original cards |
| --- | ---: | ---: |
| Ultimate Hebrew / Pealim v0.30, complete audio | 14,607 | 28,904 |
| Gimel vocabulary | 1,715 | 3,430 |
| Gimel verbs | 1,163 | 2,326 |
| Tatoeba Hebrew audio sentences | 1,086 | 3,258 |
| **Total selected** | **18,571** | **37,918** |

The non-audio Pealim package is retained as an alternative download, not imported a second time. The selected packages are installed in this Mac's Ivrit database. The app bundle itself contains the original story/lexicon seeds and importer, not the third-party packages.

Original English/Russian/multilingual fields remain in the database as provenance. They are not displayed as review definitions. Imported media is preserved, but audio playback and arbitrary Anki card-template rendering are not implemented. Tatoeba is a sentence archive, rather than a Hebrew word-definition dictionary.

## Build and run from source

Requirements: macOS, Xcode Command Line Tools, Rust via rustup, Python 3 for deck import. Rune is pinned to `a7f276c3630f85a06a0230295da4d2bd172d8d3b`.

```sh
./scripts/bootstrap.sh
cargo run
```

Use a bundle for native notification identity:

```sh
./scripts/bundle.sh
open target/bundle/Ivrit.app
```

This produces a locally ad-hoc-signed development app, not a notarized distribution build. The bundle importer invokes `python3` from the app environment.

Initialize the local database without opening a window:

```sh
cargo run -- --init-db
```

Import via **Deck library → Choose .apkg files…**, or:

```sh
python3 scripts/import_anki.py \
  --db "$HOME/Library/Application Support/Ivrit/ivrit.sqlite3" \
  decks/ultimate-hebrew-pealim-v0.30-complete-audio.apkg \
  decks/hebrew-gimel-473958092.apkg \
  decks/hebrew-gimel-verbs-1065168474.apkg \
  decks/hebrew-tatoeba-audio-2086474061.apkg
```

Reimporting an identical package is idempotent. Different package versions/variants remain separate source records; import one preferred version. Legacy `.anki2` and `.anki21` collections are supported. Compressed `.anki21b` needs Python's optional `zstandard` package; collections using normalized modern Anki model metadata are rejected with instructions to re-export with **Support older Anki versions** enabled. This prevents silently losing named fields and templates.

## Data and scheduling

Default database: `~/Library/Application Support/Ivrit/ivrit.sqlite3`.

Set `IVRIT_DATA_DIR=/some/directory` for an isolated profile. Back up the directory while Ivrit is closed. No server or model API is used during study.

- `stories`, `lexemes`, `lexeme_forms`: editable source content and lookup forms.
- `marked_words`, `word_occurrences`: one collected surface per language, with multiple encounters retained.
- `cards`, `srs_state`, `review_log`: review material and persistent scheduling/history.
- `decks`, `note_types`, `templates`, `notes`: heterogeneous Anki schemas and original fields.
- `media`, `media_refs`, `import_sources`, `import_schema`: assets and import provenance.
- `study_sessions`, `settings`: daily times, pause state and preferences.

Normalization removes niqqud, punctuation and bidi controls; it is not a morphological analyzer. Different senses with the same spelling currently share one collected schedule. Definitions are matched from curated local entries or provided by the learner, not generated automatically for every imported word.

The scheduler is **SM-2-style**, with one-/ten-minute learning steps, relearning after lapses, ease changes and graduated day intervals. It is not FSRS and does not reproduce Anki's scheduler or import the learner's Anki review history. See `src/scheduler.rs` for the exact rules; preview labels and committed ratings use the same implementation.

## Verification

```sh
cargo test
python3 -m unittest discover -s tests -p 'test_*.py' -v
python3 scripts/validate_content.py
python3 scripts/content_coverage.py
clang -fobjc-arc -fmodules -Wall -Wextra tests/native_smoke.m \
  -framework Cocoa -framework UserNotifications -o target/native-smoke
./target/native-smoke
python3 scripts/smoke_app.py
```

The final smoke check opens the bundled app in an isolated profile for ten seconds to exercise the actual Rune/winit + AppKit event loop, then closes that test process.

Rune can render isolated, in-memory preview scenes without changing the learner database:

```sh
mkdir -p artifacts
cargo run -- --scene reader --snap artifacts/reader.png
cargo run -- --scene answer --snap artifacts/answer.png
cargo run -- --scene sessions --snap artifacts/sessions.png
```

Other scenes: `review`, `ambient`, `words`, `decks`, `complete`. Generated screenshots and local deck binaries are ignored by `.gitignore`.

## Project layout

`src/app.rs` coordinates learning state and reminder delivery; `src/ui.rs` builds Rune views. `src/store.rs` owns SQLite access. `native/macos.m` provides AppKit blur, dock, file picker, window focus and notifications through `src/platform.rs`. `scripts/import_anki.py` imports packages transactionally. `migrations/001_initial.sql` defines the initial schema. The content seeds live in `content/`; `scripts/build_content.py` regenerates `story-lexicon.json` from the editable target notes.
