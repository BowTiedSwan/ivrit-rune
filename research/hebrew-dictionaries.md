# Hebrew dictionary data sources: access, licensing, and provenance

> Historical research snapshot. The later [definition acquisition](definition-acquisition.md)
> now bundles attributed Hebrew WordNet candidates and corrects the gloss-row
> counts: 6,609 fragments mix definitions and examples. Its counts and import
> status supersede the recommendations and no-import provenance below.

**Prepared:** 2026-11-08  
**Scope:** sources that could supply Hebrew lexical data or Hebrew–Hebrew glosses for a learner app (Ulpan Gimel through advanced).  
**Bottom line:** there is **no clean, comprehensive, openly licensed Hebrew–Hebrew learner dictionary** available as a turnkey corpus. The two realistically usable Hebrew-gloss resources are **Hebrew Wiktionary** (CC BY-SA 4.0, community quality, needs parsing) and the **Hebrew WordNet in Open Multilingual Wordnet** (permissive license, ~6.6k Hebrew glosses, formal and dated). Everything else is either forms-only, English-glossed, restricted, or proprietary.

> **Provenance statement:** no licensed corpus was copied into this repository and no third-party definitions or examples were used to generate `content/lexicon.json`. All 100 entries are marked `source: "original-ai-draft"`. The counts below come from public metadata and from inspection of downloaded dumps/samples in a temporary directory, not from importing text into the app.

---

## 1. Comparison table

| Source | What it is | Hebrew–Hebrew glosses? | Measured size / coverage | License and obligations | Fit for this app |
|---|---|---|---|---|---|
| **Hebrew Wiktionary** (`he.wiktionary.org`) | Community-written dictionary of Hebrew | **Yes**, definitions are normally in Hebrew | 25,323 entry pages (site count, 2026-11-08); dump has 37,581 total pages, 31,374 in namespace 0 including redirects; 14.5 MB `.xml.bz2` | **CC BY-SA 4.0** + GFDL. Attribution, license notice, and **share-alike** for adapted text | Best open source for Hebrew–Hebrew definitions, but variable quality, wikitext templates, redirects, and spelling/vocalization inconsistency |
| **English Wiktionary via Kaikki/Wiktextract** | Machine-readable extraction of English Wiktionary | **No** — glosses are English | 14,397 distinct Hebrew words; 57.4 MB JSONL; extracted 2026-10-30 from the 2026-10-01 dump | Derived from Wiktionary; **CC BY-SA** obligations apply; cite Wiktextract/Kaikki | Useful for gloss checking, translation hints, POS, and forms; **not** a source of Hebrew–Hebrew definitions |
| **Hebrew WordNet (OMW)** | WordNet synsets with Hebrew lemmas and Hebrew glosses | **Yes** | 13,482 rows; **5,325 unique lemmas**; **6,609 Hebrew gloss lines**; vocalized; 2007 | Custom permissive license (Ordan & Wintner / University of Haifa): use, copy, modify, distribute for any purpose without fee, **provided the copyright notice appears on all copies**. No share-alike | Best permissively licensed Hebrew-gloss source; good for core semantic glosses, but formal, dated (2007), limited modern/colloquial coverage |
| **Wikidata Lexemes** | Structured lexemes, forms, senses | Sparse Hebrew glosses | Growing, but Hebrew coverage and gloss depth are thin | **CC0** for lexeme/entity data | Good for stable IDs, forms, and cross-references; not a definition corpus |
| **UniMorph Hebrew** (`heb`) | Morphological paradigms | No definitions | Unvocalized (`heb`) and vocalized (`heb-voc`) form sets; source is Wiktionary; annotated by Omer Goldman | **CC BY-SA 3.0** | Excellent for validating inflected forms and paradigm coverage; share-alike applies |
| **Sefaria** | Jewish source texts and translations | No (source texts, not a dictionary) | ~26 GB, ~85,000 files | **Per-text** license: Public Domain, CC0, CC BY, CC BY-SA, or **CC BY-NC**; check each text’s `license` field | Good for verifying Jewish terminology and context; **not** a learner dictionary; NC texts cannot be used in a commercial product |
| **Tatoeba** | Multilingual example sentences | No | Large; Hebrew subset available | Default **CC BY 2.0 FR**, per-sentence licenses; attribution required | Useful for natural example sentences if attributed; not definitions |
| **Project Ben-Yehuda** | Digitized Hebrew literature and a literary lexicon | Partial / literary | 22,248 lexicon entries; 5 dictionary/lexicon works | Rights vary by work (public domain vs. permission); site labels status; no clean bulk dictionary license | Historical/literary reference only; archaic, OCR issues, not learner-graded |
| **Ma’agarim** (Academy of the Hebrew Language) | Historical dictionary of Hebrew | Yes, scholarly | Large historical corpus | Registration/terms-based; automated request returned **403**; do not scrape | Not a redistribution source without explicit permission |
| **Hebrew Academy terminology site** | Official technical terms | Definitions/terms in Hebrew | Large term database | Footer states **“כל הזכויות שמורות לאקדמיה ללשון העברית”** (all rights reserved) | Reference only; permission required for reuse |
| **Milog / Rav-Milim / Even-Shoshan** | Commercial dictionaries | Yes | Large | Proprietary / all rights reserved; no open license | Cannot reuse without a commercial license |

---

## 2. What was actually checked

### 2.1 Hebrew Wiktionary

- Main page reports **25,323 entry pages** as of 2026-11-08.
- The public dump `hewiktionary-latest-pages-articles.xml.bz2` is **14,486,302 bytes**. It contains **37,581 `<page>` elements**, of which **31,374 are namespace 0**; the difference from the site’s “entry pages” count is largely redirects and other namespace-0 pages that the site does not count as content entries.
- Entries use MediaWiki templates such as `{{ניתוח דקדוקי}}` (grammatical analysis), `{{פירוש נוסף}}` (disambiguation), and numbered definition lines. Example: `מפתח` includes vocalized headword, gender, root, inflection notes, images, and multiple senses.
- Spelling variants and redirects are common: `תפילה` redirects to `תפלה`, so a naive title-based import would miss or duplicate entries.
- Hebrew Wiktionary definitions are usually Hebrew, but quality, register, and length vary; some entries are stubs or heavily template-dependent.

**Implication:** usable, but only with a parser that resolves redirects, strips templates, preserves sense numbering, and normalizes ktiv male/haser spelling. CC BY-SA share-alike must be handled deliberately.

### 2.2 Hebrew WordNet (Open Multilingual Wordnet)

- File: `wns/heb/wn-data-heb.tab` from `omwn/omw-data`.
- Measured: **13,482 lines**, **5,325 unique lemmas**, **6,609 `heb:def` gloss lines**.
- Glosses are vocalized Hebrew, e.g. `כל דבר שיש לו קיום` (“anything that has existence”).
- Citation: Noam Ordan and Shuly Wintner, “Hebrew WordNet: a test case of aligning lexical databases across languages,” *International Journal of Translation* 19(1), 2007.
- License file states permission to use, copy, modify, and distribute for any purpose without fee or royalty, provided the copyright notice and disclaimer appear on all copies. Copyright: 2007 Noam Ordan and Shuly Wintner, University of Haifa.

**Implication:** the most straightforward open Hebrew-gloss source legally, but it is a 2007 lexical resource: formal, sometimes encyclopedic, with limited coverage of modern slang, technology, and everyday spoken usage. Glosses need simplification for learners.

### 2.3 English Wiktionary / Kaikki

- Kaikki’s Hebrew page: **14,397 distinct words**, **57.4 MB JSONL**, extracted 2026-10-30 from the 2026-10-01 English Wiktionary dump.
- Definitions are English glosses. Hebrew entries include POS, forms, etymology, and translations, but not Hebrew–Hebrew definitions.

**Implication:** good for cross-checking sense boundaries, POS, and forms, but cannot supply the app’s Hebrew definitions directly without translation, which would create a derivative work and add another quality risk.

### 2.4 Wikidata Lexemes

- Lexicographical data (Lexemes, Forms, Senses) is **CC0**.
- Hebrew coverage exists but is sparse and inconsistent; glosses are often missing or short.

**Implication:** safe to use for identifiers and forms; not sufficient as a definition source.

### 2.5 UniMorph Hebrew

- `unimorph/heb` provides unvocalized (`heb`) and vocalized (`heb-voc`) forms, sourced from Wiktionary and partially verified by native speakers.
- License: **CC BY-SA 3.0**.

**Implication:** useful for checking that each lemma’s inflection set is plausible and for generating paradigm drills. Because it is share-alike, keep any imported paradigm table in a separately licensed data layer.

### 2.6 Sefaria

- Sefaria-Export is a public dataset of ~26 GB / ~85,000 files.
- Licensing is **per text**, generally Public Domain, CC0, CC BY, CC BY-SA, or CC BY-NC. There is no single repository-wide license.

**Implication:** useful for checking terminology in context (e.g., `מניין`, `כשרות`, `אבלות`), but not a dictionary. Any commercial use must exclude CC BY-NC texts; even permissive texts require per-text attribution review.

### 2.7 Tatoeba

- Default sentence license: **CC BY 2.0 FR**; individual sentences can carry other licenses.
- Attribution is required; audio may have additional restrictions.

**Implication:** a possible future source of natural examples, but this draft does not use it. Original examples avoid attribution entanglement.

### 2.8 Project Ben-Yehuda

- Site reports **22,248 lexicon entries** and **5 dictionary/lexicon works**, alongside a large literary corpus.
- Rights are mixed: some works are marked public domain, others are made available by permission. There is no single open dictionary license, and texts are historical/literary rather than learner-graded.

**Implication:** culturally valuable, but not a clean corpus for a modern learner app.

### 2.9 Restricted or proprietary sources

- **Ma’agarim**: automated access returned 403; registration/terms apply. Do not scrape or redistribute.
- **Hebrew Academy terminology**: “all rights reserved.” Reference only.
- **Milog, Rav-Milim, Even-Shoshan**: proprietary; assume all rights reserved.
- **BDB / Strong’s**: public domain but English and biblical; not modern Hebrew–Hebrew.

---

## 3. Licensing implications for the app

1. **Original content is the cleanest layer.** The 100 entries in `content/lexicon.json` are original drafts and can be licensed independently. Keep `source: "original-ai-draft"` so provenance is visible.
2. **CC BY-SA is not just attribution.** If Hebrew Wiktionary text is adapted and merged into the app’s database, the adapted material and potentially the combined database may need to be distributed under CC BY-SA. This is a product/legal decision, not a formatting detail. Prefer a separate `community` dataset with its own license notice, or use Wiktionary only for inspiration/fact-checking, not text reuse.
3. **Hebrew WordNet is permissive but requires its notice.** Include the copyright/disclaimer notice in an attribution screen or data-licenses file. It does not impose share-alike, which makes it the safest source for gloss enrichment.
4. **UniMorph is share-alike.** Keep imported paradigms in a separate layer with CC BY-SA 3.0 notice.
5. **CC0 (Wikidata) requires no attribution**, but source documentation is still good practice.
6. **Sefaria’s CC BY-NC texts** must be excluded from any commercial build. Do not assume “Sefaria” means “free to reuse.”
7. **Tatoeba sentences** require per-sentence attribution; original examples avoid this.
8. **This is not legal advice.** Counsel should review any plan to redistribute CC BY-SA or CC BY-NC material, especially in a paid app.

A practical provenance schema for future imports:

```json
{
  "source": "he-wiktionary",
  "source_url": "https://he.wiktionary.org/wiki/...",
  "source_revision": "oldid",
  "license": "CC-BY-SA-4.0",
  "retrieved_at": "2026-11-08",
  "review_status": "unreviewed"
}
```

Do not silently overwrite `source: "original-ai-draft"` when enriching an entry; keep field-level provenance if original and imported text are mixed.

---

## 4. Recommended acquisition strategy

**Now (shipping):**
- Use the original 100-entry lexicon.
- Do not import Wiktionary or WordNet text into the app until attribution/share-alike policy is decided.

**Next (enrichment, in priority order):**
1. **Hebrew WordNet** for core glosses and synonym candidates. Simplify glosses into learner Hebrew; keep the original gloss and attribution separately.
2. **UniMorph Hebrew** for form/paradigm validation. Compare generated forms against the lexicon’s `forms` arrays.
3. **Wikidata Lexemes** for stable IDs and additional forms (CC0).
4. **Hebrew Wiktionary** only with a deliberate CC BY-SA compliance plan, a redirect/template parser, and a separate data layer.
5. **Sefaria** only for contextual verification of Jewish terms, with per-text license filtering.
6. **Tatoeba** only if attributed example sentences are wanted later.

**Do not use:** Ma’agarim, Hebrew Academy terms, Milog, Rav-Milim, Even-Shoshan without explicit permission.

---

## 5. Pedagogical QA still required

The lexicon is a **draft**, not a validated teaching resource. Automated checks confirm structure, not Hebrew correctness or level appropriateness.

### 5.1 Mandatory native-speaker review

- Read every definition and example aloud; confirm natural modern Hebrew.
- Check grammatical gender, number, construct state, and possessive forms.
- Check verb binyan, tense, person, and spelling in each `forms` array.
- Confirm that the example actually uses the target word in a natural, unambiguous way.
- Confirm that definitions use vocabulary easier than the target word and do not define a word by itself or a trivial inflection.
- Check for circular or overly generic definitions (especially abstract nouns such as `התנהלות`, `אחריות`, `קדושה`).

### 5.2 Level calibration

- Current draft distribution: **48 gimel, 37 dalet, 15 advanced**; **94 nouns, 5 verbs, 1 adjective**.
- The set is noun-heavy. A follow-up pass should add high-frequency verbs and adjectives, especially for daily-life, relationships, and work.
- Levels are provisional and were not calibrated against a specific Ulpan syllabus or CEFR mapping. A teacher should re-level entries against the target curriculum.

### 5.3 Vocalization and spelling

- Entries are unvocalized (ktiv male). Decide whether the app shows niqqud for Gimel learners; if yes, add it in a separate reviewed field rather than altering the lemma.
- Several form arrays contain ambiguous unvocalized strings (e.g., construct/possessive forms that collapse together without niqqud). Native review should disambiguate or trim them.
- Normalize spelling variants consistently (e.g., `מטריה` vs `מטרייה`, `תפילה` vs `תפלה`).

### 5.4 Content and sensitivity

- Review family/relationship entries (divorce, inheritance, mourning) for tone and cultural sensitivity.
- Review religious entries for accuracy across communities and avoid presenting one custom as universal.
- Check that examples do not reinforce stereotypes or exclude non-traditional family structures.

### 5.5 Data quality checks already run

- Valid JSON array of exactly 100 objects.
- Required fields present; IDs sequential (`he-0001`–`he-0100`).
- All `language` values are `he`; all `source` values are `original-ai-draft`.
- Levels restricted to `gimel`, `dalet`, `advanced`; topics restricted to the eight requested topics.
- No Latin characters in lemmas, forms, definitions, or examples.
- `forms` arrays are non-empty, unique, and include the lemma first.
- Each example contains at least one listed surface form.
- No exact lemma substring appears in its own definition (a coarse circularity check; human review still needed).

Run the structural check with:

```bash
python3 -m json.tool content/lexicon.json > /dev/null
```

### 5.6 Suggested review workflow

1. Automated schema/lint pass (above).
2. Native-speaker pass on definitions and examples, entry by entry.
3. Teacher pass on level and topic fit.
4. Nikud/spelling pass if the product displays vocalization.
5. Final sign-off recorded per entry (`review_status`, reviewer, date).

Until steps 2–5 are complete, treat the lexicon as **pedagogically unverified**.

---

## 6. Reproduction notes

Public endpoints used for inspection (not vendored into the repo):

```bash
# Hebrew Wiktionary dump (CC BY-SA 4.0)
curl -O https://dumps.wikimedia.org/hewiktionary/latest/hewiktionary-latest-pages-articles.xml.bz2

# Hebrew WordNet in OMW (permissive, attribution required)
curl -O https://raw.githubusercontent.com/omwn/omw-data/master/wns/heb/wn-data-heb.tab
curl -O https://raw.githubusercontent.com/omwn/omw-data/master/wns/heb/LICENSE

# UniMorph Hebrew (CC BY-SA 3.0)
# https://github.com/unimorph/heb
```

All counts in this document are snapshots from 2026-11-08 and will drift as the source projects change. Re-check licenses and sizes before any import.

---

## 7. Summary recommendation

- **Ship original content first.** It is legally clean and pedagogically controllable.
- **Use Hebrew WordNet as the first enrichment source** if permissively licensed Hebrew glosses are needed.
- **Treat Hebrew Wiktionary as a separate, share-alike community layer**, not as a free bulk dictionary to absorb.
- **Use UniMorph and Wikidata for forms**, not definitions.
- **Do not describe the current lexicon as validated or corpus-derived.** It is an original AI draft pending native-speaker and teacher review.
