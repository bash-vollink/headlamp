#!/usr/bin/env bash
# Validate and harness-test every extension in the repo, and the scaffold
# (`headlamp ext new`) in both languages. Exits non-zero on failure.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --quiet --manifest-path src-tauri/Cargo.toml
HL=src-tauri/target/debug/headlamp
"$HL" ext validate extensions/examples/*
for d in extensions/examples/*; do
  "$HL" ext test "$d" | tail -1
done
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for lang in ts python; do
  "$HL" ext new "$tmp/new-$lang" --lang "$lang" --no-git > /dev/null
  "$HL" ext validate "$tmp/new-$lang" > /dev/null
  printf 'scaffold (%s): ' "$lang"
  "$HL" ext test "$tmp/new-$lang" | tail -1
done
echo "all extension tests passed"
