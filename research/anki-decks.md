# Hebrew Anki deck research

## Recommendation

- **Gimel vocabulary and verbs** are the closest level-labelled baseline for a learner around ulpan Gimel. The vocabulary deck excludes verbs, so use the companion verbs deck as well. Gimel is an approximate educational fit, not a validated CEFR equivalence or a guarantee that each entry suits a particular story. Both use Russian glosses and transcription, not Hebrew definitions; neither has audio.
- **Ultimate Hebrew / Pealim v0.30 complete audio** is a much broader vocabulary, morphology and frequency pool. Its scope extends well beyond Gimel, and includes conjugation, plurals, gender and same-spelling notes, not just individual vocabulary entries. Frequency and morphology can help discovery but are not a grade-level guarantee. Import the audio variant only: the non-audio variant is an alternative package of the same release, not additional independent content.
- **Tatoeba audio** is an additional sentence-context and audio archive, not a word-definition source. Its multilingual translations and original MorphMan difficulty ordering are useful context, but difficulty is not independently validated for these stories or learners.

## Inventory and provenance

The local packages were inspected as ZIP archives using their `collection.anki2` SQLite databases. Counts are notes and generated cards, respectively; these are not unique word counts. Sizes, SHA-256 hashes, and media-map entry counts are recorded in [`../decks/manifest.json`](../decks/manifest.json). Media-map counts include non-audio files and must not be interpreted as audio counts.

| Package | Notes / cards | Source and observations |
| --- | ---: | --- |
| `hebrew-gimel-473958092.apkg` | 1,715 / 3,430 | [AnkiWeb: Gimel](https://ankiweb.net/shared/info/473958092). Hebrew, transcription and Russian. No verbs; no audio. Listing updated 2013-12-08. |
| `hebrew-gimel-verbs-1065168474.apkg` | 1,163 / 2,326 | [AnkiWeb: Gimel verbs](https://ankiweb.net/shared/info/1065168474). Hebrew, transcription, label and Russian. No audio. |
| `hebrew-tatoeba-audio-2086474061.apkg` | 1,086 / 3,258 | [AnkiWeb: Tatoeba sentences](https://ankiweb.net/shared/info/2086474061). Listing reports 1,086 audio recordings; the package has 1,087 total media-map entries. Listing updated 2019-12-29. |
| `ultimate-hebrew-pealim-v0.30-complete-audio.apkg` | 14,607 / 28,904 | [Author's v0.30 audio asset](https://git.magnezi.org/nevo/hebrew_flash_cards/releases/download/v0.30/hebrew_complete_audio.apkg); [source project](https://git.magnezi.org/nevo/hebrew_flash_cards). Local SHA-256 independently matched the downloaded release asset. |
| `ultimate-hebrew-pealim-v0.30-complete.apkg` | 14,607 / 28,904 | [Author's v0.30 non-audio asset](https://git.magnezi.org/nevo/hebrew_flash_cards/releases/download/v0.30/hebrew_complete.apkg). Local SHA-256 independently matched the downloaded release asset. Retain as an alternative, not a second import. |

The [Ultimate Hebrew AnkiWeb listing](https://ankiweb.net/shared/info/1291627755) is an older listing than the selected release and its counts disagree with the v0.30 archives; even its description and sample note count differ from one another. It is useful background, not evidence of the exact version or counts in these packages. The author lists Pealim as a source of word data, conjugations and audio, literary sources for examples, and subtitle-derived frequency data. Source snapshots are preserved under `research/sources/`.

## Use in the app and coverage limits

The intended import archives original note fields, card templates and media for the selected packages, but preserves them as source material rather than replacing curated content. Media is archived; playback is not implemented yet. Only words collected by the user **and** supplied with curated Hebrew definitions enter the review queue, with one marked schedule per normalized surface. English and Russian glosses are not treated as Hebrew definitions. Normalization can merge distinct senses or spellings, so one schedule per surface does not imply one meaning per surface.

All 24 stories have target definitions. That does not establish exhaustive coverage of every word or inflected form in the stories or decks. Unknown words need local manual Hebrew enrichment before they can enter the queue; these packages do not automatically provide Hebrew definitions. Counts do not measure story overlap, coverage, accuracy, or suitability, and no quantitative coverage audit is claimed here. Gimel forms, Pealim inflections and Tatoeba sentences may overlap or mismatch under normalization. Review context, sense, spelling and pronunciation before reuse.

## Maintenance and rights

The Gimel and Tatoeba listings are old and may be unmaintained; check current sources and correctness before relying on them. The Pealim project is a separate, evolving source, so pin the selected release and hashes rather than assuming the AnkiWeb listing describes the same build.

Download availability is **not** permission to redistribute. Rights may differ for deck compilation, source text, translations, recordings, images and underlying dictionary material. Check the relevant licenses and permissions for each component and intended use, including redistribution, before bundling or publishing anything. No license clearance or bundled-distribution promise is implied by this inventory.
