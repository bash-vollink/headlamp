#!/usr/bin/env bash
# Show or bump Headlamp's version (semver) in package.json, src-tauri/Cargo.toml
# and src-tauri/tauri.conf.json (a cargo test checks they agree).
#
#   scripts/version.sh                 print version and the next build number
#   scripts/version.sh patch|minor|major
#   scripts/version.sh 1.2.3
#
# The build number (CFBundleVersion) isn't stored: scripts/build.sh uses the git
# commit count, so every committed build gets a higher one.
set -euo pipefail
cd "$(dirname "$0")/.."

current=$(node -p 'require("./package.json").version')
build=$(git rev-list --count HEAD)
if [[ $# -eq 0 ]]; then
  echo "version $current, build $build (next commit: $((build + 1)))"
  exit 0
fi
IFS=. read -r MA MI PA <<<"${current%%-*}"
case "$1" in
  patch) next="$MA.$MI.$((PA + 1))" ;;
  minor) next="$MA.$((MI + 1)).0" ;;
  major) next="$((MA + 1)).0.0" ;;
  [0-9]*.[0-9]*.[0-9]*) next=$1 ;;
  *) echo "usage: $0 [patch|minor|major|X.Y.Z]" >&2; exit 2 ;;
esac
node - "$next" <<'JS'
const fs = require('fs')
const next = process.argv[2]
for (const f of ['package.json', 'src-tauri/tauri.conf.json']) {
  const s = fs.readFileSync(f, 'utf8')
  fs.writeFileSync(f, s.replace(/("version":\s*")[^"]+(")/, `$1${next}$2`))
}
const cargo = 'src-tauri/Cargo.toml'
fs.writeFileSync(cargo, fs.readFileSync(cargo, 'utf8').replace(/^version = "[^"]+"/m, `version = "${next}"`))
JS
# Refresh package-lock.json and Cargo.lock without touching dependencies.
npm install --package-lock-only --ignore-scripts --silent >/dev/null 2>&1 || true
(cd src-tauri && cargo update --workspace --offline --quiet 2>/dev/null || cargo metadata --format-version 1 >/dev/null)
echo "$current → $next"
