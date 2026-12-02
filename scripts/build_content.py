#!/usr/bin/env python3
"""Build the original target-word lexicon from its editable notes.

No model API, scraped definitions, or translations are used at runtime.
These original AI-authored drafts still need native-speaker pedagogical review.
"""
import json
import re
from pathlib import Path

root = Path(__file__).resolve().parents[1]
stories = json.loads((root / "content/stories.json").read_text())
notes = {}
for line in (root / "content/target-notes.txt").read_text().splitlines():
    if not line.strip():
        continue
    surface, lemma, definition, example = line.split("|")
    notes[surface] = (lemma, definition, example)
# Permit an explicitly curated lemma as a target as well as its noted surface.
for value in list(notes.values()):
    notes.setdefault(value[0], value)
entries = []
for story in stories:
    for index, surface in enumerate(story["targetWords"]):
        lemma, definition, example = notes[surface]
        # Bind the real clickable tokens, including attached Hebrew prefixes.
        # Do not manufacture conjugations or use arbitrary substring matching.
        tokens = re.findall(r"[א-ת]+", " ".join(story["paragraphs"]))
        forms = list(dict.fromkeys([lemma, surface] + [token for token in tokens
            if re.fullmatch(r"[ובכלמשה]{0,3}" + re.escape(surface), token)]))
        entries.append({
            "id": f"{story['id']}-target-{index+1}", "language": "he",
            "lemma": lemma, "forms": forms,
            "level": story["level"], "topic": story["topic"],
            # The notes do not encode grammatical categories. Do not infer them
            # from spelling: ל can also be a preposition on a noun.
            "partOfSpeech": "other",
            "definition": definition, "example": example, "source": "original-ai-draft",
        })
(root / "content/story-lexicon.json").write_text(json.dumps(entries, ensure_ascii=False, indent=2)+"\n")
print(f"Built {len(entries)} target entries for {len(stories)} stories.")
