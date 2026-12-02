#!/usr/bin/env python3
"""Structural/content coverage checks; this is not a substitute for a Hebrew editor."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def normalize(word):
    return re.sub(r"[\u0591-\u05c7]", "", word).strip(".,!?;:־\"'()״׳")


def validate():
    stories = json.loads((ROOT / "content/stories.json").read_text())
    lexicon = json.loads((ROOT / "content/lexicon.json").read_text())
    extra = ROOT / "content/story-lexicon.json"
    if extra.exists():
        lexicon += json.loads(extra.read_text())
    topics = {"daily-life", "travel", "relationships", "family", "judaism", "sports", "technology", "work"}
    levels = {"gimel", "dalet", "hei", "vav"}
    ids = set()
    terms = set()
    for entry in lexicon:
        assert entry["language"] == "he", entry["id"]
        assert entry["level"] in levels, entry["id"]
        for key in ("lemma", "definition", "example"):
            assert re.search(r"[א-ת]", entry[key]), (entry["id"], key)
        terms |= {normalize(w) for w in [entry["lemma"], *entry["forms"]]}
    missing = []
    targets = {entry['id']: entry for entry in lexicon}
    for story in stories:
        assert story["id"] not in ids, story["id"]
        ids.add(story["id"])
        assert story["level"] in levels and story["topic"] in topics, story["id"]
        assert story["language"] == "he", story["id"]
        text = " ".join(story["paragraphs"])
        assert len(text.split()) >= 60, (story["id"], "story too short")
        tokens = set(re.findall(r"[א-ת]+", text))
        for index, word in enumerate(story["targetWords"]):
            entry = targets[f"{story['id']}-target-{index+1}"]
            assert tokens.intersection(entry['forms']), (story["id"], "clickable target absent", word)
            if normalize(word) not in terms:
                missing.append((story["id"], word))
    assert {s["topic"] for s in stories} == topics, "Missing story topic"
    for level in levels:
        for topic in topics:
            assert sum(s['level'] == level and s['topic'] == topic for s in stories) >= 2, (level, topic)
    assert not missing, f"Targets lacking Hebrew definitions: {missing}"
    print(f"Validated {len(stories)} stories, {len(lexicon)} lexicon records, all eight topics, and complete target coverage.")


if __name__ == "__main__":
    validate()
