"""Tests for scripts/import_anki.py.

Run with either:
    python3 -m unittest tests.test_import_anki
    python3 -m pytest tests/test_import_anki.py
"""

from __future__ import annotations

import importlib.util
import json
import sqlite3
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "import_anki.py"


def _load_importer():
    spec = importlib.util.spec_from_file_location("import_anki_under_test", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


importer = _load_importer()

MODELS = {
    "1": {
        "id": 1,
        "name": "Hebrew Basic",
        "type": 0,
        "mod": 1700000000,
        "flds": [
            {"name": "Front", "ord": 0},
            {"name": "Back", "ord": 1},
            {"name": "Example", "ord": 2},
        ],
        "tmpls": [
            {
                "name": "Card 1",
                "ord": 0,
                "qfmt": "{{Front}}",
                "afmt": "{{FrontSide}}<hr id=answer>{{Back}}<br>{{Example}}",
            }
        ],
        "css": ".card { font-family: sans-serif; }",
    }
}
DECKS = {"1": {"id": 1, "name": "Hebrew::Basics", "desc": "Test deck"}}


def _create_collection(path: Path) -> None:
    connection = sqlite3.connect(path)
    connection.executescript(
        """
        CREATE TABLE col (
            id INTEGER PRIMARY KEY, crt INTEGER, mod INTEGER, scm INTEGER,
            ver INTEGER, dty INTEGER, usn INTEGER, ls INTEGER,
            conf TEXT, models TEXT, decks TEXT, dconf TEXT, tags TEXT
        );
        CREATE TABLE notes (
            id INTEGER PRIMARY KEY, guid TEXT, mid INTEGER, mod INTEGER,
            usn INTEGER, tags TEXT, flds TEXT, sfld TEXT, csum INTEGER,
            flags INTEGER, data TEXT
        );
        CREATE TABLE cards (
            id INTEGER PRIMARY KEY, nid INTEGER, did INTEGER, ord INTEGER,
            mod INTEGER, usn INTEGER, type INTEGER, queue INTEGER, due INTEGER,
            ivl INTEGER, factor INTEGER, reps INTEGER, lapses INTEGER,
            left INTEGER, odue INTEGER, odid INTEGER, flags INTEGER, data TEXT
        );
        CREATE INDEX ix_notes_usn ON notes (usn);
        CREATE INDEX ix_cards_usn ON cards (usn);
        """
    )
    connection.execute(
        "INSERT INTO col VALUES (1, 1700000000, 1700000000, 1700000000, 11, 0, 0, 0, "
        "'{}', ?, ?, '{}', '{}')",
        (json.dumps(MODELS), json.dumps(DECKS)),
    )
    flds = "שָׁלוֹם\x1fשלום, ברכה\x1f<img src=\"picture.png\"> דוגמה"
    connection.execute(
        "INSERT INTO notes VALUES (10, 'guid-1', 1, 1700000000, 0, 'tag1 tag2', "
        "?, 'שָׁלוֹם', 0, 0, '')",
        (flds,),
    )
    connection.execute(
        "INSERT INTO cards VALUES (20, 10, 1, 0, 1700000000, 0, 0, 0, 5, 0, "
        "2500, 0, 0, 0, 0, 0, 0, '')"
    )
    connection.commit()
    connection.close()


def _make_apkg(
    directory: Path,
    collection_member: str = "collection.anki2",
    media: bool = True,
    extra_members: dict[str, bytes] | None = None,
) -> Path:
    collection_path = directory / "collection.sqlite"
    _create_collection(collection_path)
    package_path = directory / "deck.apkg"
    with zipfile.ZipFile(package_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr(collection_member, collection_path.read_bytes())
        if media:
            zf.writestr("media", json.dumps({"0": "picture.png"}))
            zf.writestr("0", b"\x89PNG\r\n\x1a\nfake-image-bytes")
        for name, data in (extra_members or {}).items():
            zf.writestr(name, data)
    collection_path.unlink()
    return package_path


class ImportAnkiTests(unittest.TestCase):
    def test_same_spelling_prompt_uses_explicit_word_field(self):
        fields = {"Words": '<div>חַיָּב</div><div>מה המשמעויות?</div>', "WordNoNikkud": "חייב"}
        self.assertEqual(importer._display_surface(fields, "", "he"), "חייב")

    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory(prefix="ivrit-anki-test-")
        self.directory = Path(self.tempdir.name)
        self.db = self.directory / "app.sqlite"

    def tearDown(self) -> None:
        self.tempdir.cleanup()

    def query(self, sql: str, params=()):
        connection = sqlite3.connect(self.db)
        connection.row_factory = sqlite3.Row
        try:
            return connection.execute(sql, params).fetchall()
        finally:
            connection.close()

    def test_import_preserves_fields_schema_media_and_is_idempotent(self) -> None:
        package = _make_apkg(self.directory)
        first = importer.import_apkg(package, self.db)
        self.assertEqual(first["notes"], 1)
        self.assertEqual(first["cards"], 1)
        self.assertEqual(first["media"], 1)
        self.assertEqual(first["collection"], "collection.anki2")

        notes = self.query("SELECT * FROM notes")
        self.assertEqual(len(notes), 1)
        fields = json.loads(notes[0]["fields_json"])
        self.assertEqual(fields["Front"], "שָׁלוֹם")
        self.assertEqual(fields["Back"], "שלום, ברכה")
        self.assertIn("<img", fields["Example"])  # raw markup preserved
        raw = json.loads(notes[0]["raw_json"])
        self.assertIn("\x1f", raw["flds"])

        cards = self.query("SELECT * FROM cards")
        self.assertEqual(len(cards), 1)
        self.assertEqual(cards[0]["surface"], "שָׁלוֹם")
        self.assertEqual(cards[0]["example"], "דוגמה")  # visible text only
        # There is no lexicon entry yet, so the card is pending, not shown.
        self.assertEqual(cards[0]["eligible"], 0)
        self.assertIsNone(cards[0]["lexeme_id"])

        decks = self.query(
            "SELECT d.name, COUNT(n.id) AS notes FROM decks d "
            "LEFT JOIN notes n ON n.deck_id = d.id GROUP BY d.id"
        )
        self.assertEqual(decks[0]["name"], "Hebrew::Basics")
        self.assertEqual(decks[0]["notes"], 1)

        media = self.query("SELECT * FROM media")
        self.assertEqual(len(media), 1)
        self.assertEqual(media[0]["filename"], "picture.png")
        self.assertEqual(bytes(media[0]["data"]), b"\x89PNG\r\n\x1a\nfake-image-bytes")
        refs = self.query("SELECT * FROM media_refs")
        self.assertEqual(len(refs), 1)
        self.assertEqual(refs[0]["target"], "picture.png")
        self.assertEqual(refs[0]["media_id"], media[0]["id"])
        self.assertEqual(refs[0]["owner_type"], "note")

        schema_names = {row["name"] for row in self.query("SELECT name FROM import_schema")}
        self.assertIn("notes", schema_names)
        self.assertIn("cards", schema_names)
        sources = self.query("SELECT * FROM import_sources")
        self.assertEqual(len(sources), 1)
        self.assertEqual(sources[0]["note_count"], 1)

        # Re-importing the same package must not duplicate anything.
        second = importer.import_apkg(package, self.db)
        self.assertEqual(second["sha256"], first["sha256"])
        self.assertEqual(len(self.query("SELECT * FROM notes")), 1)
        self.assertEqual(len(self.query("SELECT * FROM cards")), 1)
        self.assertEqual(len(self.query("SELECT * FROM media")), 1)
        self.assertEqual(len(self.query("SELECT * FROM import_sources")), 1)

    def test_anki21_member_is_supported(self) -> None:
        package = _make_apkg(self.directory, collection_member="collection.anki21", media=False)
        summary = importer.import_apkg(package, self.db)
        self.assertEqual(summary["collection"], "collection.anki21")
        self.assertEqual(len(self.query("SELECT * FROM cards")), 1)

    def test_lexicon_match_promotes_imported_card_to_eligible(self) -> None:
        connection = importer.open_database(self.db)
        try:
            connection.execute(
                "INSERT INTO lexemes "
                "(id, language, lemma, normalized, forms_json, definition, example, "
                " source, created_at, updated_at) "
                "VALUES ('lex-1', 'he', 'שלום', 'שלום', '[\"שלום\"]', "
                " 'שלום, ברכה', 'שלום, מה שלומך?', 'seed', 1, 1)"
            )
            connection.commit()
        finally:
            connection.close()

        package = _make_apkg(self.directory)
        importer.import_apkg(package, self.db)
        card = self.query("SELECT * FROM cards")[0]
        self.assertEqual(card["eligible"], 1)
        self.assertEqual(card["lexeme_id"], "lex-1")
        self.assertEqual(card["definition"], "שלום, ברכה")
        state = self.query("SELECT * FROM srs_state WHERE card_id = ?", (card["id"],))
        self.assertEqual(len(state), 1)
        self.assertEqual(state[0]["state"], "new")

    def test_cli_imports(self) -> None:
        package = _make_apkg(self.directory)
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--db", str(self.db), str(package)],
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("1 notes, 1 cards", result.stdout)
        self.assertEqual(len(self.query("SELECT * FROM cards")), 1)

    def test_path_traversal_member_is_rejected(self) -> None:
        package = _make_apkg(
            self.directory,
            extra_members={"../../escape.txt": b"nope"},
        )
        with self.assertRaises(importer.AnkiImportError) as caught:
            importer.import_apkg(package, self.db)
        self.assertIn("traversal", str(caught.exception))

    def test_zstd_collection_without_module_has_explicit_error(self) -> None:
        package = _make_apkg(
            self.directory, collection_member="collection.anki21b", media=False
        )
        with mock.patch.object(importer, "_load_zstandard", return_value=None):
            with self.assertRaises(importer.AnkiImportError) as caught:
                importer.import_apkg(package, self.db)
        message = str(caught.exception)
        self.assertIn("zstandard", message)
        self.assertIn("collection.anki21b", message)

    def test_malicious_media_map_name_is_rejected(self) -> None:
        collection_path = self.directory / "collection.sqlite"
        _create_collection(collection_path)
        package = self.directory / "bad-media.apkg"
        with zipfile.ZipFile(package, "w") as zf:
            zf.writestr("collection.anki2", collection_path.read_bytes())
            zf.writestr("media", json.dumps({"0": "../evil.png"}))
        collection_path.unlink()

        with self.assertRaises(importer.AnkiImportError) as caught:
            importer.import_apkg(package, self.db)
        self.assertIn("traversal", str(caught.exception))

    def test_missing_collection_errors(self) -> None:
        package = self.directory / "empty.apkg"
        with zipfile.ZipFile(package, "w") as zf:
            zf.writestr("readme.txt", b"hello")
        with self.assertRaises(importer.AnkiImportError) as caught:
            importer.import_apkg(package, self.db)
        self.assertIn("collection.anki2", str(caught.exception))

    def test_hebrew_surface_ignores_sort_ids_flags_and_translations(self) -> None:
        cases = [
            ({"sentence_id": "1990097", "heb": "אני מאחל לך הרבה מזל.", "eng": "Good luck"}, "1990097", "אני מאחל לך הרבה מזל."),
            ({"ShowSingular": "1", "Singular": "בַּיִת", "Meaning": "house"}, "1", "בַּיִת"),
            ({"Infinitive": "ללכת", "ConjugatedForm": "הלכתי"}, "ללכת", "הלכתי"),
            ({"Front": "house", "Back": "בית"}, "house", "בית"),
        ]
        for fields, sort, expected in cases:
            with self.subTest(fields=fields):
                self.assertEqual(importer._display_surface(fields, sort, "he"), expected)


if __name__ == "__main__":
    unittest.main()
