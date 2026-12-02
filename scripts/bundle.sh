#!/usr/bin/env bash
# scripts/bundle.sh — build a runnable Ivrit.app bundle.
#
#   ./scripts/bundle.sh
#   IVRIT_BIN=ivrit-rune ./scripts/bundle.sh
#   IVRIT_APP_NAME=Ivrit ./scripts/bundle.sh
#
# Copies the release binary as Contents/MacOS/Ivrit plus native/Info.plist, and
# the python importer + migrations under Contents/Resources so that
# scripts/import_anki.py keeps resolving its migrations via __file__.parents:
#
#   Ivrit.app/Contents/Resources/scripts/import_anki.py
#   Ivrit.app/Contents/Resources/migrations/001_initial.sql

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

APP_NAME="${IVRIT_APP_NAME:-Ivrit}"
BIN_PATH="${IVRIT_BIN_PATH:-}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
PYTHON_IMPORTER="$ROOT/scripts/import_anki.py"
MIGRATIONS_SQL="$ROOT/migrations/001_initial.sql"

# ---- build ---------------------------------------------------------------

if [[ -z "$BIN_PATH" ]]; then
    cargo build --release
    for candidate in "$TARGET_DIR/release/ivrit" "$TARGET_DIR/release/ivrit-rune"; do
        if [[ -x "$candidate" ]]; then
            BIN_PATH="$candidate"
            break
        fi
    done
fi

if [[ -z "$BIN_PATH" || ! -x "$BIN_PATH" ]]; then
    # Fall back to the newest executable artifact in the target dir.
    BIN_PATH="$(find "$TARGET_DIR/release" -maxdepth 1 -type f -perm +111 -print 2>/dev/null | head -n 1 | tr -d '\n')"
fi

if [[ -z "$BIN_PATH" || ! -x "$BIN_PATH" ]]; then
    echo "error: no release binary found under $TARGET_DIR/release (set IVRIT_BIN)" >&2
    exit 1
fi
echo "using binary: $BIN_PATH"

# ---- assemble bundle ------------------------------------------------------

APP_DIR="$TARGET_DIR/bundle/$APP_NAME.app"
BIN_DIR="$APP_DIR/Contents/MacOS"
RES_DIR="$APP_DIR/Contents/Resources"
rm -rf "$APP_DIR"
mkdir -p "$BIN_DIR" "$RES_DIR/scripts" "$RES_DIR/migrations"
mkdir -p "$RES_DIR/generation" "$RES_DIR/licenses"
cp "$ROOT/generation/connector.py" "$ROOT/generation/opencode.json" "$RES_DIR/generation/"
cp "$ROOT/research/sources/hebrew-wordnet/LICENSE" "$RES_DIR/licenses/Hebrew-WordNet.txt"

cp "$BIN_PATH" "$BIN_DIR/$APP_NAME"
cp "$ROOT/native/Info.plist" "$APP_DIR/Contents/Info.plist"

# Resources for the importer: scripts/import_anki.py resolves
# Resources/migrations/001_initial.sql via Path(__file__).parents[1].
if [[ -f "$PYTHON_IMPORTER" ]]; then
    cp "$PYTHON_IMPORTER" "$RES_DIR/scripts/import_anki.py"
else
    echo "warning: $PYTHON_IMPORTER missing, bundle ships without importer" >&2
fi
if [[ -f "$MIGRATIONS_SQL" ]]; then
    cp "$MIGRATIONS_SQL" "$RES_DIR/migrations/001_initial.sql"
else
    echo "warning: $MIGRATIONS_SQL missing, bundle ships without migrations" >&2
fi

# Ad-hoc signature keeps Gatekeeper quiet during development.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP_DIR" 2>/dev/null >/dev/null || echo "warning: codesign failed" >&2
fi

echo "bundled: $APP_DIR"
echo "run:     open \"$APP_DIR\""
