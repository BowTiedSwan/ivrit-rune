#!/usr/bin/env python3
"""Build an attributed lookup pool, not automatically reviewable lexical cards.

OMW splits original glosses on semicolons, labeling examples as heb:def too.
Only the first fragment is a candidate definition; a contextual check is still
required. No inferred prefixes or inflected forms are installed.
"""
import collections
import hashlib
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'research/sources/hebrew-wordnet/wn-data-heb.tab'


def normalize(text):
    return re.sub(r'\s+', ' ', re.sub(r'[\u0591-\u05c7]', '', text).replace('-', ' ')).strip()


def build():
    synsets = collections.defaultdict(lambda: {'lemmas': [], 'fragments': []})
    for line in SOURCE.read_text().splitlines():
        row = line.split('\t')
        if line.startswith('#') or len(row) < 3:
            continue
        if row[1] == 'heb:lemma' and not row[2].startswith('!') and row[2] != 'GAP':
            synsets[row[0]]['lemmas'].append(row[2])
        elif row[1] == 'heb:def':
            synsets[row[0]]['fragments'].append(row[3])
    ranks = {r['lemma']: r['rank'] for r in json.loads((ROOT / 'artifacts/core-vocabulary-candidates.json').read_text())}
    counts = collections.Counter(normalize(w.strip('.,:;!?״"')) for s in json.loads((ROOT / 'content/stories.json').read_text()) for p in s['paragraphs'] for w in p.split())
    pool = collections.defaultdict(list)
    for sid, row in synsets.items():
        if not row['fragments']:
            continue
        definition = row['fragments'][0]
        # Short, Hebrew-only candidates. Discard obvious sentences and markup.
        if not 8 <= len(definition) <= 220 or re.search(r'[A-Za-z<>!?]', definition):
            continue
        if definition.startswith(('אני ', 'אתה ', 'הוא ', 'היא ', 'הם ', 'הן ', 'מישהו דופק')):
            continue
        for lemma in row['lemmas']:
            key = normalize(lemma)
            if not re.fullmatch(r'[א-ת][א-ת ׳״]*', key) or len(key) < 2:
                continue
            if any(s['id'] == sid for s in pool[key]):
                continue
            pool[key].append({'id': sid, 'lemma': lemma, 'definition': definition,
                'source': 'Hebrew WordNet', 'url': 'https://github.com/omwn/omw-data/blob/main/wns/heb/wn-data-heb.tab',
                'license': 'Hebrew WordNet permissive license (2007)'})
    selected = sorted(pool, key=lambda k: (-int(counts[k] > 0), ranks.get(k, 99999), -counts[k], k))[:2000]
    entries = {key: pool[key] for key in selected}
    result = {'source': 'Hebrew WordNet / OMW', 'retrieved': '2026-11-08',
        'sha256': hashlib.sha256(SOURCE.read_bytes()).hexdigest(),
        'notice': (SOURCE.parent / 'LICENSE').read_text(),
        'review_status': 'source candidates; contextual validation required before use',
        'entries': entries}
    (ROOT / 'content/dictionary-sources.json').write_text(json.dumps(result, ensure_ascii=False, indent=2)+'\n')
    report = {'raw_gloss_fragments': sum(len(s['fragments']) for s in synsets.values()),
        'synsets_with_glosses': sum(bool(s['fragments']) for s in synsets.values()),
        'filtered_available_headwords': len(pool), 'bundled_headwords': len(entries),
        'bundled_lemma_sense_pairs': sum(map(len, entries.values())),
        'bundled_distinct_definition_texts': len({s['definition'] for v in entries.values() for s in v}),
        'exact_story_surface_matches': sum(k in counts for k in entries)}
    (ROOT / 'research/dictionary-counts.json').write_text(json.dumps(report, indent=2)+'\n')
    print(json.dumps(report, indent=2))


if __name__ == '__main__':
    build()
