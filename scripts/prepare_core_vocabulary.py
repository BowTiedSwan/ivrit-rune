#!/usr/bin/env python3
"""Read-only inventory for an authored ~1,000-headword learner lexicon."""
import collections
import html
import json
import re
import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def clean(value):
    value = re.sub(r'<[^>]+>|\[sound:[^]]+\]', '', html.unescape(value or ''))
    value = re.sub(r'[\u0591-\u05c7\u200e\u200f]', '', value)
    return value.strip(' \n\t.,!?;:״׳\"()')


def inventory():
    db = sqlite3.connect(Path.home() / 'Library/Application Support/Ivrit/ivrit.sqlite3')
    candidates = {}
    morphology = collections.defaultdict(set)
    for fields, in db.execute('SELECT fields_json FROM notes'):
        f = json.loads(fields)
        word = clean(f.get('Word', ''))
        if word and re.fullmatch('[א-ת]+', word):
            rank = re.search(r'Core #(\d+)', f.get('Frequency', ''))
            item = candidates.setdefault(word, dict(lemma=word, glosses=[], rank=99999, forms=[word]))
            gloss = clean(f.get('Meaning', ''))
            if gloss and gloss not in item['glosses']: item['glosses'].append(gloss)
            if rank: item['rank'] = min(item['rank'], int(rank[1]))
            morphology[word].add(word)
        lemma = clean(f.get('Infinitive') or f.get('Singular') or '')
        if lemma:
            for key in ['Infinitive', 'ReferenceForm', 'ConjugatedForm', 'Singular', 'Plural']:
                form = clean(f.get(key, ''))
                if re.fullmatch('[א-ת]+', form): morphology[form].add(lemma)
    current = json.loads((ROOT/'content/lexicon.json').read_text()) + json.loads((ROOT/'content/story-lexicon.json').read_text())
    existing = {clean(e['lemma']) for e in current}
    for e in current:
        for form in e['forms']: morphology[clean(form)].add(clean(e['lemma']))
    stories = json.loads((ROOT/'content/stories.json').read_text())
    words = collections.Counter(re.findall('[א-ת]+', ' '.join(p for s in stories for p in s['paragraphs'])))
    for word, count in words.items():
        matches = morphology.get(word, set())
        if not matches:
            # Suggestions only, not automatic production lookup.
            for n in [1, 2]:
                if len(word)>n+2 and all(c in 'ובכלמשה' for c in word[:n]) and word[n:] in morphology:
                    matches = morphology[word[n:]]
                    break
        for lemma in matches:
            if lemma in candidates:
                candidates[lemma]['storyCount'] = candidates[lemma].get('storyCount', 0) + count
                candidates[lemma]['forms'].append(word)
    rows = sorted((v for k,v in candidates.items() if k not in existing),
                  key=lambda x: (-bool(x.get('storyCount')), -x.get('storyCount',0), x['rank'], x['lemma']))
    dest = ROOT/'artifacts/core-vocabulary-candidates.json'
    dest.write_text(json.dumps(rows, ensure_ascii=False, indent=2)+'\n')
    print(f'{len(existing)} existing headwords; {len(rows)} candidates. {dest}')
    for i,e in enumerate(rows[:760]):
        print(f"{i+1}. {e['lemma']} | {'; '.join(e['glosses'])} | {','.join(dict.fromkeys(e['forms']))} | rank {e['rank']}")


if __name__ == '__main__': inventory()
