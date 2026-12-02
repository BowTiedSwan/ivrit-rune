#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
REV=a7f276c3630f85a06a0230295da4d2bd172d8d3b
if [ ! -d vendor/rune/.git ]; then
  mkdir -p vendor
  git clone --no-checkout https://github.com/anomalyco/rune.git vendor/rune
  git -C vendor/rune checkout "$REV"
elif [ "$(git -C vendor/rune rev-parse HEAD)" != "$REV" ]; then
  echo "vendor/rune differs from the pinned revision; preserve local changes and check it manually." >&2
  exit 1
fi
cargo build --locked
