# Hebrew content review

The collection now contains 64 original stories. On 8 November 2026 the main **Astra Fast** model directly read and revised the original stories, authored the expansion, reviewed all target notes and the 100-entry base lexicon, and checked narrative logic, grammar, reference, register and meaning. This is an AI editorial review, not a professional Hebrew-teacher certification. Learner definitions and examples remain Hebrew-only.

## Changes and editorial choices

- **השתיים** is valid literary Hebrew for “the two women,” not a grammatical mistake. **שתיהן** is the more everyday equivalent when the meaning is “both of them.” The market story now uses clear everyday references rather than the original construction. Literary forms can still occur intentionally at Vav.
- Rewrote the market purchase/payment sequence, the airport gate-change timing, and the basketball countdown (**לסיום המשחק**). Replaced vague **חסר לו סידור** with an explicit missing ride, and unnatural references to “slow results” with a concrete running pace. Clarified who teaches the family recipe and which action completes the work handoff.
- New prose covers 32 additional situations beyond the first 32-story four-level revision. It deliberately recycles selected earlier vocabulary instead of making every target slot a new lemma.
- Separated **Hei** and **Vav**. The progression now has source-supported emphases and auditable excerpts in `content/curriculum.json`; institutional differences and remaining gaps are recorded in [ulpan-curriculum.md](ulpan-curriculum.md).
- Corrected the base definition **כשגשם**, clarified drawer/passport/ticket definitions, broadened **תור** to include an appointment, and distinguished product warranty from personal responsibility. Broadened sports definitions beyond scoring points or becoming physically stronger. Revised password, application and security explanations.
- Lexicon generation now adds actual prefixed target tokens found in prose, rather than passing coverage merely because a target is a substring. The validator checks an actual clickable written form and two stories in every topic×level cell.
- Existing seeded card meanings are refreshed by their exact lexeme link; personal definitions, review history and due dates are preserved. This behavior has a regression test.

- Clarified who asks to learn the family recipe; adjusted several definitions and examples for accuracy, agreement with the headword, and ordinary usage.
- Reconciled overlapping entries where a general definition had been restricted to a single context, including מועד, יעילות and ברכה. Distinct senses such as the geographical and personal meanings of גבול are intentional, not conflicting translations.
- Replaced the generator's spelling-based part-of-speech guess with `other` for all story-target entries. This existing schema value means **unspecified**, not an assertion that the word belongs to a particular grammatical class. The manually curated base lexicon retains its categories.
- Story-target forms include the exact form in context, sometimes with prefixes such as ש or ב. They are lookup forms, not a full morphological analysis. Definitions describe the headword, while examples often show the story form.

## Remaining limitations

- Levels are editorial estimates, not calibrated proficiency levels: gimel stories still contain past-tense verbs, prefixes, idioms and abstract vocabulary, and individual words can appear at different levels in different contexts. Have a qualified Hebrew teacher evaluate progression, reading time and learner comprehension across all eight topics.
- Hebrew without niqqud can be ambiguous. Some base-lexicon forms overlap other words or senses; lookup behavior may surface more than one relevant entry. Forms are selective and not exhaustive, and gendered or related noun forms are not a complete inflection table.
- Some definitions describe only the sense used in a story or topic. For example, עדכון can mean a software update or new information, and ברכה can refer to a wish or religious words. A future sense-aware design should make the intended context explicit rather than merge unrelated senses automatically.
- Religious practices and terminology vary by community; the brief explanations are introductory, not religious guidance. Medical, legal and security scenarios are illustrative, not advice.
- The validator checks structure, exact-token target availability, topic×level coverage and minimum length; grammar assessment comes from the editorial read, not the validator. `content_coverage.py` separately checks the quoted grammar evidence and reports vocabulary recycling and source-list gaps. Full proficiency also requires listening, speaking and writing practice.
