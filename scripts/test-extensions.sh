#!/usr/bin/env bash
# Validate and harness-test every bundled extension. Exits non-zero on failure.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --quiet --manifest-path src-tauri/Cargo.toml
HL=src-tauri/target/debug/headlamp
"$HL" ext validate extensions/examples/* extensions/bitwarden
for d in extensions/examples/* extensions/bitwarden; do
  "$HL" ext test "$d" | tail -1
done
for s in authenticator remember-session not-installed not-logged-in own-session own-session-invalid; do
  "$HL" ext test extensions/bitwarden --script "extensions/bitwarden/test/$s.json" | tail -1
done
node --test extensions/bitwarden/test/*.test.ts 2>&1 | grep -E "^ℹ (pass|fail)"
echo "all extension tests passed"
