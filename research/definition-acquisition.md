# Online Hebrew definition acquisition — 2026-11-08

## Result

Bundled **2,000 distinct normalized Hebrew headwords**, containing **2,668
headword/sense pairs** and **2,244 distinct candidate definition texts**, in
`content/dictionary-sources.json`. No model calls were used to build this pool.
The file includes the full Hebrew WordNet copyright/license notice. The app
bundle also carries `Contents/Resources/licenses/Hebrew-WordNet.txt`.

These are source candidates, not 2,000 newly review-ready or individually
human-verified cards. They supply definitions to the on-demand connector,
which checks the clicked word's sense against its saved paragraph and copies
a suitable definition verbatim. Luna generates a definition only when none
fits, plus any missing example. Existing complete cards require no call.

## Research and important correction

Using the configured Browse extension, searched Google for
**הגדרה פשוטה אחריות מילון עברי** and inspected the actual
[Hebrew Wiktionary entry](https://he.wiktionary.org/wiki/אחריות), the
[Hebrew WordNet directory](https://github.com/omwn/omw-data/tree/main/wns/heb),
and its [conversion script](https://github.com/omwn/omw-data/blob/main/wns/heb/heb2tab.py).
Downloaded the public TSV, README and LICENSE into `research/sources/hebrew-wordnet/`.

The earlier research reported **6,609 Hebrew gloss rows**. This is **not 6,609
definitions**: the conversion script splits a gloss on semicolons and labels
every fragment `heb:def`, including example sentences. There are 3,748 synsets
with such fragments. Even the first fragment can occasionally be an example,
so none are silently installed as authoritative sense mappings.

The reproducible selection script keeps short Hebrew-only first fragments,
rejects obvious sentences and source-marked approximate lemmas (`!`) and GAPs,
keeps senses separate, deduplicates identical normalized headword/synset pairs,
and prioritizes exact story surfaces and imported frequency ranks. It produces
3,918 eligible candidate headwords, then bundles 2,000. Of those, 360 are exact
written-form matches in the stories. This is not inflection/lemma coverage.
No speculative morphology from the prior candidate inventory is installed.

Spot-checked definitions include:

| Word | Source definition | Sense |
|---|---|---|
| אחריות | התכונה המאפיינת את מי שניתן לסמוך עליו | reliability |
| משמעות | הרעיון אליו מתכוונים במסר כלשהו (כתוב או שנאמר בעל פה) | intended meaning |
| תקציב | סכום כסף אשר מוקצב למטרה מסויימת | allocated money |
| גבול | קו דמיוני בינלאומי המפריד בין שתי מדינות והשטח הסמוך לקו זה | national border |
| קשר | קירבה בין שני אנשים, בעיקר קירבה רגשית | relationship |
| בחירה | העדפת משהו מתוך שתי אפשרויות נתונות או יותר | choice |
| מטרה | הדבר אשר למענו נעשות פעולות כלשהן | goal |

These texts retain original spelling. Many source definitions are formal rather
than learner-graded; contextual selection can reject unsuitable ones.

## Sources and reuse

- **Hebrew WordNet**, Noam Ordan and Shuly Wintner / University of Haifa, 2007:
  permissive reuse with full copyright notice and disclaimer. Chosen source.
- **Hebrew Wiktionary:** genuine Hebrew definitions, CC BY-SA 4.0; inspected,
  but no Wiktionary text was included in this pool.
- **Milog / Academy:** useful results for simple-definition searches, but not
  openly reusable corpora. No text was imported from those results or Google's
  AI Overview.

Rebuild: `python3 scripts/build_dictionary.py`. Counts and input SHA-256 are
recorded in `research/dictionary-counts.json` and the bundled JSON respectively.
This acquisition supersedes the old research recommendation to postpone imports.

## Runtime verification

The logged-in OpenCode connector successfully selected WordNet sense
`13421832-n` for **תקציב** and copied its definition verbatim; the response and
session ID are saved in `artifacts/connector-source-smoke.json`.

The bundled app then prepared the learner's two pending words, **הופיעה** and
**חייב**, using `openai/gpt-6-luna`, with one attempt each. Their definitions,
examples and session provenance are cached in the learner database. The
source-field repair removed quiz instructions from 96 card displays while
preserving all 37,920 existing schedule rows. A pre-upgrade SQLite backup and
`artifacts/verify_enrichment_upgrade.py` verify card IDs, schedules, histories,
notes/media, encounters, sessions and personal definitions.
