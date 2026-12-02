#!/usr/bin/env python3
"""Import Anki .apkg packages into an Ivrit Rune SQLite database.

Usage:
    python3 scripts/import_anki.py --db PATH FILE...

Design notes
------------
* Only the Python standard library is required.  ``collection.anki21b``
  (zstd-compressed SQLite) needs the optional ``zstandard`` package; it is
  imported lazily and a clear error is emitted when it is missing.
* Nothing is extracted to the filesystem using archive-controlled names.  The
  collection is written to a private temporary file, opened read-only, and
  media is stored as bounded BLOBs in the destination database.
* Archive members are validated before reading: absolute paths, ``..``
  traversal, symlinks, encrypted members, duplicate names and oversized
  entries are rejected.  Per-member and total-size limits guard against zip
  bombs.
* Notes, models, templates, raw field blobs, decks, collection schema and media
  provenance are preserved.  HTML is stored verbatim and only reduced to plain
  text by a non-executing HTML parser when a display surface is needed.
* Imports are transactional per package and idempotent: the package SHA-256
  and stable note/card keys are used in UPSERTs, so re-importing the same file
  does not duplicate rows.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import html
import io
import json
import mimetypes
import os
import re
import sqlite3
import sys
import tempfile
import time
import zipfile
from html.parser import HTMLParser
from pathlib import Path
from typing import Any, Iterable, Iterator
from urllib.parse import unquote

# ---------------------------------------------------------------------------
# Limits
# ---------------------------------------------------------------------------

MAX_MEMBERS = 20_000
MAX_MEMBER_BYTES = 256 * 1024 * 1024
MAX_TOTAL_UNCOMPRESSED = 1024 * 1024 * 1024
MAX_COLLECTION_BYTES = 512 * 1024 * 1024
MAX_DISPLAY_TEXT = 4_000
MAX_SCHEMA_SQL = 8 * 1024 * 1024

COLLECTION_MEMBERS = ("collection.anki21b", "collection.anki21", "collection.anki2")

DEFINITION_FIELD_NAMES = {
    "definition",
    "definitions",
    "def",
    "meaning",
    "meanings",
    "gloss",
    "glosses",
    "translation",
    "translations",
    "back",
    "הגדרה",
    "פירוש",
    "משמעות",
    "תרגום",
}
EXAMPLE_FIELD_NAMES = {
    "example",
    "examples",
    "sentence",
    "sentences",
    "usage",
    "דוגמה",
    "דוגמאות",
    "משפט",
    "משפט לדוגמה",
    "שימוש",
}
CONTEXT_FIELD_NAMES = {"context", "הקשר", "הקשר במשפט"}

MEDIA_REF_RE = re.compile(
    r"""(?:src|href)\s*=\s*["']([^"']+)["']|\[sound:([^\]]+)\]""",
    re.IGNORECASE,
)


class AnkiImportError(Exception):
    """A package could not be imported safely."""


# ---------------------------------------------------------------------------
# Small utilities
# ---------------------------------------------------------------------------


def _now() -> int:
    return int(time.time())


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _safe_archive_name(name: str) -> str:
    """Validate a name taken from a ZIP or media map.

    The importer never extracts using archive names, but rejecting traversal
    here keeps malicious packages from ever influencing a future path.
    """
    if not isinstance(name, str) or not name or "\x00" in name:
        raise AnkiImportError("archive contains an invalid empty/NUL name")
    if len(name) > 1024:
        raise AnkiImportError(f"archive member name is too long: {name[:64]!r}...")
    if name.startswith(("/", "\\")) or re.match(r"^[A-Za-z]:", name):
        raise AnkiImportError(f"archive contains an absolute path: {name!r}")
    if "\\" in name:
        raise AnkiImportError(f"archive contains a backslash path: {name!r}")
    parts = name.split("/")
    if any(part == ".." for part in parts):
        raise AnkiImportError(f"archive contains a path traversal: {name!r}")
    if any(part == "" for part in parts[:-1]):
        raise AnkiImportError(f"archive contains an empty path component: {name!r}")
    return name


def _read_limited(stream: io.BufferedIOBase, limit: int, label: str) -> bytes:
    chunks: list[bytes] = []
    total = 0
    while True:
        chunk = stream.read(1024 * 1024)
        if not chunk:
            break
        total += len(chunk)
        if total > limit:
            raise AnkiImportError(f"{label} exceeds the {limit} byte limit")
        chunks.append(chunk)
    return b"".join(chunks)


def _validate_archive(zf: zipfile.ZipFile) -> dict[str, zipfile.ZipInfo]:
    infos: dict[str, zipfile.ZipInfo] = {}
    total = 0
    for index, info in enumerate(zf.infolist()):
        if index >= MAX_MEMBERS:
            raise AnkiImportError(f"archive has more than {MAX_MEMBERS} members")
        name = _safe_archive_name(info.filename)
        if info.is_dir():
            continue
        if name in infos:
            raise AnkiImportError(f"archive contains duplicate member {name!r}")
        if info.flag_bits & 0x1:
            raise AnkiImportError(f"archive member {name!r} is encrypted")
        mode = (info.external_attr >> 16) & 0o170000
        if mode == 0o120000:
            raise AnkiImportError(f"archive member {name!r} is a symlink")
        if info.file_size < 0 or info.file_size > MAX_MEMBER_BYTES:
            raise AnkiImportError(
                f"archive member {name!r} is {info.file_size} bytes; "
                f"the limit is {MAX_MEMBER_BYTES}"
            )
        total += info.file_size
        if total > MAX_TOTAL_UNCOMPRESSED:
            raise AnkiImportError(
                f"archive expands to more than {MAX_TOTAL_UNCOMPRESSED} bytes"
            )
        infos[name] = info
    if not infos:
        raise AnkiImportError("archive is empty")
    return infos


def _read_member(
    zf: zipfile.ZipFile, info: zipfile.ZipInfo, limit: int = MAX_MEMBER_BYTES
) -> bytes:
    with zf.open(info) as stream:
        data = _read_limited(stream, limit, f"archive member {info.filename!r}")
    if len(data) > info.file_size:
        # The central directory lied; enforce the declared size too.
        raise AnkiImportError(f"archive member {info.filename!r} grew while reading")
    return data


def _load_zstandard():
    try:
        import zstandard  # type: ignore
    except ImportError:
        return None
    return zstandard


def _decompress_zstd(data: bytes, label: str) -> bytes:
    module = _load_zstandard()
    if module is None:
        raise AnkiImportError(
            "collection.anki21b is zstd-compressed and requires the optional "
            "'zstandard' module. Install it with: python3 -m pip install zstandard"
        )
    try:
        decompressor = module.ZstdDecompressor()
        with decompressor.stream_reader(io.BytesIO(data)) as reader:
            return _read_limited(reader, MAX_COLLECTION_BYTES, label)
    except AnkiImportError:
        raise
    except Exception as exc:  # zstd errors vary by version
        raise AnkiImportError(f"could not decompress collection.anki21b: {exc}") from exc


@contextlib.contextmanager
def _collection_connection(data: bytes) -> Iterator[sqlite3.Connection]:
    if not data.startswith(b"SQLite format 3\x00"):
        raise AnkiImportError("the selected collection member is not a SQLite database")
    with tempfile.TemporaryDirectory(prefix="ivrit-rune-anki-") as directory:
        path = Path(directory) / "collection.sqlite"
        path.write_bytes(data)
        uri = "file:" + path.as_posix() + "?mode=ro"
        connection = sqlite3.connect(uri, uri=True)
        connection.row_factory = sqlite3.Row
        try:
            connection.execute("PRAGMA query_only = ON")
            yield connection
        finally:
            connection.close()


def _load_json(value: Any, default: Any) -> Any:
    if value is None:
        return default
    if isinstance(value, (bytes, bytearray, memoryview)):
        value = bytes(value).decode("utf-8", "replace")
    if isinstance(value, str):
        stripped = value.strip()
        if not stripped:
            return default
        try:
            return json.loads(stripped)
        except (TypeError, ValueError):
            return default
    return value


def _json_dump(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def _text(value: Any) -> str:
    if value is None:
        return ""
    if isinstance(value, (bytes, bytearray, memoryview)):
        return bytes(value).decode("utf-8", "replace")
    return str(value)


class _VisibleText(HTMLParser):
    """Extract text without executing anything.  Script/style contents and
    tags are dropped; entities are decoded by HTMLParser."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.parts: list[str] = []
        self._skip = 0

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        tag = tag.lower()
        if tag in ("script", "style"):
            self._skip += 1
        elif tag in ("br", "p", "div", "li", "tr", "hr"):
            self.parts.append(" ")
        elif tag == "img":
            for key, value in attrs:
                if key.lower() == "alt" and value:
                    self.parts.append(" ")
                    self.parts.append(value)
                    self.parts.append(" ")

    def handle_endtag(self, tag: str) -> None:
        if tag.lower() in ("script", "style") and self._skip:
            self._skip -= 1
        elif tag.lower() in ("p", "div", "li", "tr"):
            self.parts.append(" ")

    def handle_data(self, data: str) -> None:
        if not self._skip:
            self.parts.append(data)


def _visible_text(value: Any, limit: int = MAX_DISPLAY_TEXT) -> str:
    raw = _text(value)
    if not raw:
        return ""
    raw = re.sub(r"\[sound:[^\]]*\]", " ", raw, flags=re.IGNORECASE)
    parser = _VisibleText()
    try:
        parser.feed(raw)
        parser.close()
        text = "".join(parser.parts)
    except Exception:
        # HTMLParser is tolerant, but never let malformed markup break import.
        text = html.unescape(re.sub(r"<[^>]*>", " ", raw))
    text = re.sub(r"\s+", " ", text).strip()
    return text[:limit]


def _contains_hebrew(value: Any) -> bool:
    text = _text(value)
    return any(
        "\u05d0" <= char <= "\u05ea" or "\ufb1d" <= char <= "\ufb4f"
        for char in text
    )


def _normalize_term(value: Any) -> str:
    """Mirror src/store.rs::normalize_term: strip niqqud/cantillation, bidi
    controls and punctuation, collapse whitespace, lowercase Latin letters."""
    output: list[str] = []
    pending_space = False
    for original in _text(value):
        code = ord(original)
        if (
            0x0591 <= code <= 0x05C7
            or 0x200E <= code <= 0x200F
            or 0x202A <= code <= 0x202E
            or 0x2066 <= code <= 0x2069
        ):
            continue
        if original == "\u05be":
            char = "-"
        elif original in ("\u2018", "\u2019"):
            char = "'"
        else:
            char = original
        if char.isalnum() or char in ("'", "-"):
            if pending_space and output:
                output.append(" ")
            pending_space = False
            output.extend(char.lower())
        elif char.isspace():
            pending_space = True
    return "".join(output).strip()


def _normalize_language(language: str) -> str:
    return (language or "").strip().lower().replace("_", "-")


def _field_key(name: str) -> str:
    return re.sub(r"\s+", " ", name).strip().casefold().rstrip(":")


def _pick_field(
    fields: dict[str, str], candidates: set[str]
) -> tuple[str | None, str | None]:
    for name, value in fields.items():
        if _field_key(name) in candidates and _text(value).strip():
            return name, _text(value).strip()
    return None, None


# ---------------------------------------------------------------------------
# Schema / database
# ---------------------------------------------------------------------------


def _schema_path() -> Path:
    return Path(__file__).resolve().parent.parent / "migrations" / "001_initial.sql"


def ensure_schema(connection: sqlite3.Connection) -> None:
    path = _schema_path()
    try:
        sql = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise AnkiImportError(f"cannot read schema at {path}: {exc}") from exc
    connection.executescript(sql)


def open_database(db_path: Path) -> sqlite3.Connection:
    if db_path.parent and str(db_path.parent) not in ("", "."):
        db_path.parent.mkdir(parents=True, exist_ok=True)
    connection = sqlite3.connect(str(db_path), timeout=10)
    connection.row_factory = sqlite3.Row
    connection.execute("PRAGMA foreign_keys = ON")
    connection.execute("PRAGMA busy_timeout = 10000")
    ensure_schema(connection)
    connection.commit()
    return connection


# ---------------------------------------------------------------------------
# Collection parsing
# ---------------------------------------------------------------------------


def _collection_payload(zf: zipfile.ZipFile, infos: dict[str, zipfile.ZipInfo]) -> tuple[str, bytes]:
    member = next((name for name in COLLECTION_MEMBERS if name in infos), None)
    if member is None:
        raise AnkiImportError(
            "package does not contain collection.anki2, collection.anki21 or "
            "collection.anki21b"
        )
    data = _read_member(zf, infos[member], MAX_COLLECTION_BYTES)
    if member == "collection.anki21b":
        data = _decompress_zstd(data, member)
    if not data.startswith(b"SQLite format 3\x00"):
        raise AnkiImportError(f"{member} does not contain a SQLite database")
    return member, data


def _table_names(connection: sqlite3.Connection) -> set[str]:
    return {
        row["name"]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'table'"
        )
    }


def _read_collection_schema(connection: sqlite3.Connection) -> list[dict[str, Any]]:
    rows = connection.execute(
        "SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL"
    ).fetchall()
    schema = []
    for row in rows:
        sql = _text(row["sql"])
        if len(sql) > MAX_SCHEMA_SQL:
            sql = sql[:MAX_SCHEMA_SQL]
        schema.append(
            {"type": _text(row["type"]), "name": _text(row["name"]), "sql": sql}
        )
    return schema


def _read_col_row(connection: sqlite3.Connection) -> dict[str, Any]:
    row = connection.execute("SELECT * FROM col LIMIT 1").fetchone()
    if row is None:
        raise AnkiImportError("collection has no col row (not an Anki collection)")
    return {key: row[key] for key in row.keys()}


def _read_models_and_decks(
    col: dict[str, Any]
) -> tuple[dict[str, Any], dict[str, Any]]:
    models = _load_json(col.get("models"), {})
    decks = _load_json(col.get("decks"), {})
    if not isinstance(models, dict):
        models = {}
    if not isinstance(decks, dict):
        decks = {}
    return (
        {_text(key): value for key, value in models.items() if isinstance(value, dict)},
        {_text(key): value for key, value in decks.items() if isinstance(value, dict)},
    )


def _unique_field_names(names: Iterable[str], count: int) -> list[str]:
    result: list[str] = []
    used: dict[str, int] = {}
    names = list(names)
    for index in range(count):
        raw = names[index] if index < len(names) else ""
        base = _text(raw).strip() or f"Field {index + 1}"
        key = base.casefold()
        occurrences = used.get(key, 0) + 1
        used[key] = occurrences
        if occurrences > 1:
            base = f"{base} ({occurrences})"
        result.append(base)
    return result


def _stable_id(source_id: str, kind: str, value: Any) -> str:
    return f"anki:{source_id}:{kind}:{value}"


def _display_surface(fields: dict[str, str], sort_field: str, language: str) -> str:
    """Anki's sort field can be an ID, English gloss or display flag.

    Prefer semantically named language fields, without executing templates.
    All raw fields and template cards remain preserved independently.
    """
    names = {name.casefold(): value for name, value in fields.items()}
    preferred = ("word", "hebrew", "heb", "עברית", "conjugatedform",
                 "singular", "infinitive", "wordnonikkud", "words", "front")
    candidates = [names[name] for name in preferred if name in names]
    candidates += [sort_field, *fields.values()]
    for raw in candidates:
        visible = _visible_text(raw)
        if visible and (not language.startswith("he") or _contains_hebrew(visible)):
            return visible
    return _visible_text(sort_field) or "—"


# ---------------------------------------------------------------------------
# Import
# ---------------------------------------------------------------------------


def import_apkg(
    apkg_path: str | os.PathLike[str],
    db_path: str | os.PathLike[str],
    language: str = "he",
) -> dict[str, Any]:
    """Import one .apkg and return a summary.  Raises AnkiImportError."""
    path = Path(apkg_path)
    database_path = Path(db_path)
    language = _normalize_language(language) or "he"

    if not path.is_file():
        raise AnkiImportError(f"package not found: {path}")
    package_hash = _sha256_file(path)
    source_id = "apkg-" + package_hash[:24]
    now = _now()

    try:
        zf = zipfile.ZipFile(path)
    except (OSError, zipfile.BadZipFile) as exc:
        raise AnkiImportError(f"cannot open ZIP package: {exc}") from exc

    with zf:
        infos = _validate_archive(zf)
        collection_member, collection_data = _collection_payload(zf, infos)

        with _collection_connection(collection_data) as collection:
            tables = _table_names(collection)
            missing = {"col", "notes", "cards"} - tables
            if missing:
                raise AnkiImportError(
                    "collection is missing required table(s): " + ", ".join(sorted(missing))
                )
            col = _read_col_row(collection)
            models, decks = _read_models_and_decks(col)
            if not models and "notetypes" in tables:
                raise AnkiImportError(
                    "This package uses modern normalized Anki metadata. Export it "
                    "from Anki with 'Support older Anki versions' enabled, then import again."
                )
            collection_schema = _read_collection_schema(collection)
            note_rows = [
                {key: row[key] for key in row.keys()}
                for row in collection.execute("SELECT * FROM notes ORDER BY id")
            ]
            card_rows = [
                {key: row[key] for key in row.keys()}
                for row in collection.execute("SELECT * FROM cards ORDER BY id")
            ]
            col_meta = {
                key: _load_json(col.get(key), col.get(key))
                for key in ("models", "decks", "dconf", "tags", "conf")
            }
            col_meta.update(
                {
                    "collection_member": collection_member,
                    "version": col.get("ver"),
                    "created": col.get("crt"),
                    "schema_tables": sorted(tables),
                }
            )

        # Cards are needed to pick a deck for each note; build that link before
        # inserting notes.
        cards_by_note: dict[str, list[dict[str, Any]]] = {}
        for card in card_rows:
            cards_by_note.setdefault(_text(card.get("nid")), []).append(card)

        note_type_info: dict[str, dict[str, Any]] = {}
        for model_key, model in models.items():
            nt_id = _stable_id(source_id, "model", model_key)
            fields = model.get("flds") if isinstance(model.get("flds"), list) else []
            templates = (
                model.get("tmpls") if isinstance(model.get("tmpls"), list) else []
            )
            field_names = [
                _text(field.get("name"))
                for field in fields
                if isinstance(field, dict)
            ]
            note_type_info[model_key] = {
                "id": nt_id,
                "name": _text(model.get("name")) or f"Anki model {model_key}",
                "field_names": field_names,
                "templates": templates,
                "model": model,
            }

        # Imported media is stored as bounded BLOBs; names come from the
        # package's media map, never from a filesystem extraction.
        media_info = infos.get("media")
        media_map: dict[str, str] = {}
        if media_info is not None:
            raw_media = _read_member(zf, media_info, 32 * 1024 * 1024)
            parsed = _load_json(raw_media, {})
            if isinstance(parsed, dict):
                for archive_name, filename in parsed.items():
                    archive_name = _text(archive_name)
                    filename = _text(filename)
                    _safe_archive_name(archive_name)
                    _safe_archive_name(filename)
                    media_map[archive_name] = filename

        media_rows: list[tuple[str, str, str, int, bytes, str]] = []
        for archive_name, filename in media_map.items():
            info = infos.get(archive_name)
            if info is None:
                continue
            data = _read_member(zf, info, MAX_MEMBER_BYTES)
            mime = mimetypes.guess_type(filename)[0] or "application/octet-stream"
            media_rows.append((filename, archive_name, mime, len(data), data, package_hash))

    # ------------------------------------------------------------------
    # Write transaction
    # ------------------------------------------------------------------
    connection = open_database(database_path)
    try:
        connection.execute("BEGIN IMMEDIATE")
        try:
            # Languages row (best effort; content may use other codes later).
            connection.execute(
                "INSERT OR IGNORE INTO languages "
                "(id, name, native_name, direction, metadata_json, created_at) "
                "VALUES (?, ?, '', ?, '{}', ?)",
                (
                    language,
                    language,
                    "rtl" if language.startswith(("he", "yi")) else "ltr",
                    now,
                ),
            )

            # Import provenance first (FK target for import_schema).
            connection.execute(
                "INSERT INTO import_sources "
                "(id, kind, path, sha256, note_count, card_count, media_count, "
                " imported_at, metadata_json) "
                "VALUES (?, 'apkg', ?, ?, 0, 0, 0, ?, ?) "
                "ON CONFLICT(id) DO UPDATE SET "
                " path = excluded.path, sha256 = excluded.sha256, "
                " imported_at = excluded.imported_at, metadata_json = excluded.metadata_json",
                (
                    source_id,
                    str(path),
                    package_hash,
                    now,
                    _json_dump(col_meta),
                ),
            )

            for schema_row in collection_schema:
                connection.execute(
                    "INSERT INTO import_schema (source_id, object_type, name, sql) "
                    "VALUES (?, ?, ?, ?) "
                    "ON CONFLICT(source_id, object_type, name) DO UPDATE SET "
                    " sql = excluded.sql",
                    (
                        source_id,
                        schema_row["type"],
                        schema_row["name"],
                        schema_row["sql"],
                    ),
                )

            # Decks.
            deck_ids: dict[str, str] = {}
            for deck_key, deck in decks.items():
                deck_id = _stable_id(source_id, "deck", deck_key)
                deck_ids[deck_key] = deck_id
                name = _text(deck.get("name")) or f"Anki deck {deck_key}"
                description = _text(deck.get("desc")) or ""
                connection.execute(
                    "INSERT INTO decks "
                    "(id, language, name, description, source, source_ref, "
                    " metadata_json, created_at, updated_at) "
                    "VALUES (?, ?, ?, ?, 'anki', ?, ?, ?, ?) "
                    "ON CONFLICT(id) DO UPDATE SET "
                    " language = excluded.language, name = excluded.name, "
                    " description = excluded.description, "
                    " metadata_json = excluded.metadata_json, "
                    " updated_at = excluded.updated_at",
                    (
                        deck_id,
                        language,
                        name,
                        description,
                        deck_key,
                        _json_dump(deck),
                        now,
                        now,
                    ),
                )

            # Note types and templates.
            template_ids: dict[tuple[str, int], str] = {}
            for model_key, info in note_type_info.items():
                nt_id = info["id"]
                connection.execute(
                    "INSERT INTO note_types "
                    "(id, language, name, fields_json, templates_json, css, raw_json, "
                    " source, source_ref, created_at, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, 'anki', ?, ?, ?) "
                    "ON CONFLICT(id) DO UPDATE SET "
                    " name = excluded.name, fields_json = excluded.fields_json, "
                    " templates_json = excluded.templates_json, css = excluded.css, "
                    " raw_json = excluded.raw_json, updated_at = excluded.updated_at",
                    (
                        nt_id,
                        language,
                        info["name"],
                        _json_dump(info["model"].get("flds") or []),
                        _json_dump(info["templates"]),
                        _text(info["model"].get("css")),
                        _json_dump(info["model"]),
                        model_key,
                        now,
                        now,
                    ),
                )
                # Replace templates for idempotency.
                connection.execute("DELETE FROM templates WHERE note_type_id = ?", (nt_id,))
                for ordinal, template in enumerate(info["templates"]):
                    if not isinstance(template, dict):
                        continue
                    template_ordinal = int(template.get("ord", ordinal) or 0)
                    template_id = _stable_id(nt_id, "template", template_ordinal)
                    template_ids[(model_key, template_ordinal)] = template_id
                    connection.execute(
                        "INSERT OR REPLACE INTO templates "
                        "(id, note_type_id, name, ordinal, question_format, "
                        " answer_format, raw_json) VALUES (?, ?, ?, ?, ?, ?, ?)",
                        (
                            template_id,
                            nt_id,
                            _text(template.get("name")) or f"Card {template_ordinal + 1}",
                            template_ordinal,
                            _text(template.get("qfmt")),
                            _text(template.get("afmt")),
                            _json_dump(template),
                        ),
                    )

            # Notes.
            processed_notes: list[dict[str, Any]] = []
            notes_by_anki_id: dict[str, dict[str, Any]] = {}
            for note in note_rows:
                note_anki_id = _text(note.get("id"))
                guid = _text(note.get("guid")) or note_anki_id
                mid = _text(note.get("mid"))
                model_info = note_type_info.get(mid)
                raw_fields = _text(note.get("flds"))
                values = raw_fields.split("\x1f") if raw_fields else []
                if model_info is None:
                    nt_id = _stable_id(source_id, "model", mid)
                    model_info = {
                        "id": nt_id,
                        "name": f"Anki model {mid}",
                        "field_names": [],
                    }
                    connection.execute(
                        "INSERT OR IGNORE INTO note_types "
                        "(id, language, name, fields_json, templates_json, css, "
                        " raw_json, source, source_ref, created_at, updated_at) "
                        "VALUES (?, ?, ?, '[]', '[]', '', '{}', 'anki', ?, ?, ?)",
                        (nt_id, language, model_info["name"], mid, now, now),
                    )
                    note_type_info[mid] = model_info
                field_names = _unique_field_names(
                    model_info.get("field_names", []), max(len(values), 1)
                )
                field_map: dict[str, str] = {}
                for index, value in enumerate(values):
                    field_map[field_names[index]] = value

                related_cards = cards_by_note.get(note_anki_id, [])
                deck_key = _text(related_cards[0].get("did")) if related_cards else ""
                deck_id = deck_ids.get(deck_key)
                note_id = _stable_id(source_id, "note", guid)
                tags = [tag for tag in _text(note.get("tags")).split() if tag]
                raw_note = {key: note.get(key) for key in note.keys()}
                connection.execute(
                    "INSERT INTO notes "
                    "(id, deck_id, note_type_id, guid, fields_json, tags_json, "
                    " sfld, raw_json, source, source_ref, created_at, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'anki', ?, ?, ?) "
                    "ON CONFLICT(source, source_ref) DO UPDATE SET "
                    " deck_id = excluded.deck_id, note_type_id = excluded.note_type_id, "
                    " guid = excluded.guid, fields_json = excluded.fields_json, "
                    " tags_json = excluded.tags_json, sfld = excluded.sfld, "
                    " raw_json = excluded.raw_json, updated_at = excluded.updated_at",
                    (
                        note_id,
                        deck_id,
                        model_info["id"],
                        guid,
                        _json_dump(field_map),
                        _json_dump(tags),
                        _text(note.get("sfld")),
                        _json_dump(raw_note),
                        f"{source_id}:{guid}",
                        now,
                        now,
                    ),
                )
                processed_notes.append(
                    {
                        "id": note_id,
                        "anki_id": note_anki_id,
                        "mid": mid,
                        "sfld": _text(note.get("sfld")),
                        "fields": field_map,
                        "raw_fields": raw_fields,
                    }
                )
                notes_by_anki_id[note_anki_id] = processed_notes[-1]

            # Cards.
            card_count = 0
            for card in card_rows:
                note_anki_id = _text(card.get("nid"))
                note_record = notes_by_anki_id.get(note_anki_id)
                if note_record is None:
                    continue

                fields = note_record["fields"]
                model_key = note_record["mid"]
                model_info = note_type_info.get(model_key, {})
                surface = _display_surface(fields, _text(note_record.get("sfld")), language)

                def_name, definition_raw = _pick_field(fields, DEFINITION_FIELD_NAMES)
                example_name, example_raw = _pick_field(fields, EXAMPLE_FIELD_NAMES)
                context_name, context_raw = _pick_field(fields, CONTEXT_FIELD_NAMES)
                normalized = _normalize_term(surface)

                lexeme_id: str | None = None
                lexeme_definition: str | None = None
                lexeme_example: str | None = None
                if normalized:
                    match = connection.execute(
                        "SELECT l.id, l.definition, l.example "
                        "FROM lexemes l "
                        "LEFT JOIN lexeme_forms f ON f.lexeme_id = l.id "
                        "WHERE l.language = ? AND (l.normalized = ? OR f.normalized = ?) "
                        "ORDER BY CASE WHEN l.source = 'user' THEN 0 ELSE 1 END, "
                        "         CASE WHEN l.normalized = ? THEN 0 ELSE 1 END, "
                        "         l.sort_order, l.id LIMIT 1",
                        (language, normalized, normalized, normalized),
                    ).fetchone()
                    if match is not None:
                        lexeme_id = _text(match["id"])
                        lexeme_definition = _text(match["definition"]).strip() or None
                        lexeme_example = _text(match["example"]).strip() or None

                # A Hebrew 'Back' may just be the answer to an English prompt.
                # Only the learner lexicon supplies definitions; arbitrary original
                # fields remain available verbatim in notes.fields_json.
                explicit_example = _visible_text(example_raw)
                definition = lexeme_definition
                example = lexeme_example or (explicit_example if _contains_hebrew(explicit_example) else None)
                context = _visible_text(context_raw)
                eligible = bool(lexeme_id and _contains_hebrew(definition))

                deck_id = deck_ids.get(_text(card.get("did")))
                ord_value = int(card.get("ord") or 0)
                template_id = template_ids.get((model_key, ord_value))
                note_type_id = model_info.get("id")
                raw_card = {key: card.get(key) for key in card.keys()}
                raw_card["note_id"] = note_record["id"]
                source_ref = f"{source_id}:{_text(card.get('id'))}"
                # Strip HTML from context/definition but retain raw values in
                # notes.fields_json and notes.raw_json.
                connection.execute(
                    "INSERT INTO cards "
                    "(deck_id, note_id, note_type_id, template_id, template_ordinal, "
                    " language, surface, normalized, definition, example, context, "
                    " source, source_ref, lexeme_id, eligible, raw_json, "
                    " created_at, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'anki', ?, ?, ?, ?, ?, ?) "
                    "ON CONFLICT(source, source_ref) DO UPDATE SET "
                    " deck_id = excluded.deck_id, note_id = excluded.note_id, "
                    " note_type_id = excluded.note_type_id, "
                    " template_id = excluded.template_id, "
                    " template_ordinal = excluded.template_ordinal, "
                    " language = excluded.language, surface = excluded.surface, "
                    " normalized = excluded.normalized, definition = excluded.definition, "
                    " example = excluded.example, context = excluded.context, "
                    " lexeme_id = excluded.lexeme_id, eligible = excluded.eligible, "
                    " raw_json = excluded.raw_json, updated_at = excluded.updated_at",
                    (
                        deck_id,
                        note_record["id"],
                        note_type_id,
                        template_id,
                        ord_value,
                        language,
                        surface,
                        normalized,
                        definition,
                        example,
                        context,
                        source_ref,
                        lexeme_id,
                        1 if eligible else 0,
                        _json_dump(raw_card),
                        now,
                        now,
                    ),
                )
                card_id = connection.execute(
                    "SELECT id FROM cards WHERE source = 'anki' AND source_ref = ?",
                    (source_ref,),
                ).fetchone()["id"]
                if eligible:
                    connection.execute(
                        "INSERT INTO srs_state "
                        "(card_id, state, learning_step, due, interval_days, ease, "
                        " reps, lapses, last_review, updated_at) "
                        "VALUES (?, 'new', 0, ?, 0, 2.5, 0, 0, NULL, ?) "
                        "ON CONFLICT(card_id) DO UPDATE SET "
                        " due = CASE WHEN srs_state.reps = 0 AND srs_state.due <= 0 "
                        "            THEN excluded.due ELSE srs_state.due END, "
                        " updated_at = excluded.updated_at",
                        (card_id, now, now),
                    )
                else:
                    connection.execute(
                        "INSERT OR IGNORE INTO srs_state "
                        "(card_id, state, learning_step, due, interval_days, ease, "
                        " reps, lapses, last_review, updated_at) "
                        "VALUES (?, 'new', 0, 0, 0, 2.5, 0, 0, NULL, ?)",
                        (card_id, now),
                    )
                card_count += 1

            # Media rows.
            media_ids: dict[str, int] = {}
            for filename, archive_name, mime, size, data, package in media_rows:
                digest = _sha256_bytes(data)
                connection.execute(
                    "INSERT INTO media "
                    "(sha256, filename, mime, size, data, archive_path, source, "
                    " source_ref, metadata_json, created_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, '{}', ?) "
                    "ON CONFLICT(sha256, filename, source) DO UPDATE SET "
                    " mime = excluded.mime, size = excluded.size, "
                    " data = excluded.data, archive_path = excluded.archive_path, "
                    " source_ref = excluded.source_ref",
                    (
                        digest,
                        filename,
                        mime,
                        size,
                        sqlite3.Binary(data),
                        archive_name,
                        source_id,
                        archive_name,
                        now,
                    ),
                )
                row = connection.execute(
                    "SELECT id FROM media WHERE sha256 = ? AND filename = ? AND source = ?",
                    (digest, filename, source_id),
                ).fetchone()
                media_ids[filename] = row["id"]

            # Media references from the original note fields (never executed).
            filename_lookup = {filename.casefold(): filename for filename in media_ids}
            for note_record in processed_notes:
                for field_name, field_value in note_record["fields"].items():
                    raw_value = _text(field_value)
                    for ordinal, match in enumerate(MEDIA_REF_RE.finditer(raw_value)):
                        target = _text(match.group(1) or match.group(2))
                        if not target:
                            continue
                        target = unquote(html.unescape(target)).strip()
                        if re.match(r"^(?:https?|data|mailto):", target, re.IGNORECASE):
                            continue
                        basename = target.rsplit("/", 1)[-1]
                        resolved = filename_lookup.get(basename.casefold())
                        media_id = media_ids.get(resolved) if resolved else None
                        connection.execute(
                            "INSERT OR IGNORE INTO media_refs "
                            "(media_id, owner_type, owner_id, field, ordinal, "
                            " target, created_at) "
                            "VALUES (?, 'note', ?, ?, ?, ?, ?)",
                            (
                                media_id,
                                note_record["id"],
                                field_name,
                                ordinal,
                                target,
                                now,
                            ),
                        )

            connection.execute(
                "UPDATE import_sources SET note_count = ?, card_count = ?, "
                "media_count = ? WHERE id = ?",
                (len(processed_notes), card_count, len(media_rows), source_id),
            )
            connection.commit()
        except Exception:
            connection.rollback()
            raise
    finally:
        connection.close()

    return {
        "source": source_id,
        "sha256": package_hash,
        "collection": collection_member,
        "notes": len(processed_notes),
        "cards": card_count,
        "media": len(media_rows),
    }


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="import_anki.py",
        description="Import Anki .apkg packages into an Ivrit Rune database.",
    )
    parser.add_argument("--db", required=True, help="destination SQLite database")
    parser.add_argument(
        "--language",
        default="he",
        help="language code assigned to imported decks/cards (default: he)",
    )
    parser.add_argument(
        "--quiet", action="store_true", help="only print errors and the final summary"
    )
    parser.add_argument("files", nargs="+", help="one or more .apkg files")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    failures = 0
    imported = 0
    for filename in args.files:
        try:
            summary = import_apkg(filename, args.db, args.language)
            imported += 1
            if not args.quiet:
                print(
                    f"imported {filename}: {summary['notes']} notes, "
                    f"{summary['cards']} cards, {summary['media']} media "
                    f"({summary['collection']})"
                )
        except (AnkiImportError, OSError, sqlite3.Error) as exc:
            failures += 1
            print(f"error: {filename}: {exc}", file=sys.stderr)

    if args.quiet:
        print(f"imported {imported} package(s), {failures} failure(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
