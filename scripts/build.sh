#!/usr/bin/env bash
# Build, sign, notarize and (optionally) install Headlamp.
#
#   scripts/build.sh                 build + sign + notarize + staple + verify
#   scripts/build.sh --install       ...then quit the running Headlamp, replace
#                                    /Applications/Headlamp.app and relaunch it
#   scripts/build.sh --no-notarize   skip notarization (local testing only)
#   scripts/build.sh --skip-build    re-sign/notarize the existing bundle
#   scripts/build.sh --release       ...also write the signed update files
#                                    (Headlamp.app.tar.gz, .sig, latest.json) to
#                                    src-tauri/target/release/bundle/updater/
#
# Version: package.json's version (bump with scripts/version.sh). Build number
# (CFBundleVersion): the git commit count; uncommitted changes add "-dirty" to the
# commit shown in the app.
#
# Env: HEADLAMP_SIGN_IDENTITY  codesigning identity (SHA-1 or name); default: the
#                              only "Developer ID Application" identity
#      HEADLAMP_NOTARY_PROFILE notarytool keychain profile (default bv-notary)
#      HEADLAMP_NOTARY_KEY, HEADLAMP_NOTARY_KEY_ID, HEADLAMP_NOTARY_ISSUER
#                              App Store Connect API key (.p8 path) instead of a profile (CI)
#      TAURI_SIGNING_PRIVATE_KEY[_PASSWORD]  update signing key for --release; default:
#                              ~/.tauri/headlamp-updater.key + its password in the Keychain
#      HEADLAMP_RELEASE_NOTES  release notes shown in the update prompt
# Safe to re-run. Credentials stay in the keychain; nothing secret is printed.
set -euo pipefail
cd "$(dirname "$0")/.."

INSTALL=0 NOTARIZE=1 BUILD=1 RELEASE=0
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    --no-notarize) NOTARIZE=0 ;;
    --skip-build) BUILD=0 ;;
    --release) RELEASE=1 ;;
    -h|--help) sed -n '2,28p' "$0"; exit 0 ;;
    *) echo "unknown option: $a (see --help)" >&2; exit 2 ;;
  esac
done

APP=src-tauri/target/release/bundle/macos/Headlamp.app
ENT=src-tauri/Entitlements.plist
DEST=/Applications/Headlamp.app
BUNDLE_ID=dev.headlamp.launcher
PROFILE=${HEADLAMP_NOTARY_PROFILE:-bv-notary}
if [[ -n "${HEADLAMP_NOTARY_KEY:-}" ]]; then
  NOTARY_AUTH=(--key "$HEADLAMP_NOTARY_KEY" --key-id "${HEADLAMP_NOTARY_KEY_ID:?}" --issuer "${HEADLAMP_NOTARY_ISSUER:?}")
else
  NOTARY_AUTH=(--keychain-profile "$PROFILE")
fi
REPO=${HEADLAMP_REPO:-bash-vollink/headlamp}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/headlamp-build.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

step() { printf '\n==> %s\n' "$*"; }
die() { printf '\nerror: %s\n' "$*" >&2; exit 1; }

# --- identity -----------------------------------------------------------------
if [[ -n "${HEADLAMP_SIGN_IDENTITY:-}" ]]; then
  IDENTITY=$HEADLAMP_SIGN_IDENTITY
else
  ids=$(security find-identity -v -p codesigning | grep '"Developer ID Application:' || true)
  count=$(printf '%s' "$ids" | grep -c . || true)
  if [[ $count -eq 0 ]]; then
    die "no 'Developer ID Application' identity in your keychain.
Create one at developer.apple.com (Certificates → Developer ID Application) or set HEADLAMP_SIGN_IDENTITY."
  elif [[ $count -gt 1 ]]; then
    die "more than one Developer ID Application identity; pick one with HEADLAMP_SIGN_IDENTITY=<SHA-1>:
$ids"
  fi
  IDENTITY=$(printf '%s' "$ids" | awk '{print $2}')
  echo "identity: $(printf '%s' "$ids" | sed -E 's/^ *[0-9]+\) //')"
fi

# --- build --------------------------------------------------------------------
VERSION=$(node -p 'require("./package.json").version')
export HEADLAMP_BUILD
HEADLAMP_BUILD=$(git rev-list --count HEAD)
export HEADLAMP_COMMIT
HEADLAMP_COMMIT=$(git rev-parse --short HEAD)$(git diff --quiet HEAD -- . 2>/dev/null || echo -dirty)
if [[ $BUILD -eq 1 ]]; then
  step "Building release app $VERSION (build $HEADLAMP_BUILD, $HEADLAMP_COMMIT)"
  npm run tauri build -- --bundles app \
    --config "{\"bundle\":{\"macOS\":{\"bundleVersion\":\"$HEADLAMP_BUILD\"}}}"
fi
[[ -d $APP ]] || die "$APP not found (build first, or drop --skip-build)"
plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$APP/Contents/Info.plist"; }
echo "bundle: version $(plist CFBundleShortVersionString), build $(plist CFBundleVersion)"

# --- sign (inside out) ----------------------------------------------------------
step "Signing"
sign() { codesign --force --timestamp --options runtime --entitlements "$ENT" --sign "$IDENTITY" "$@"; }
# Nested code first: frameworks, dylibs, helper executables (none today, but be ready).
while IFS= read -r -d '' f; do
  sign "$f"
done < <(find "$APP/Contents" \( -name '*.dylib' -o -name '*.framework' -o -name '*.bundle' -o -name '*.xpc' \) -print0 2>/dev/null)
while IFS= read -r -d '' f; do
  [[ "$f" == "$APP/Contents/MacOS/headlamp" ]] && continue
  file -b "$f" | grep -q 'Mach-O' && sign "$f"
done < <(find "$APP/Contents/MacOS" -type f -print0)
# The main binary is also the `headlamp ext …` CLI; signing the bundle covers it.
sign "$APP"
codesign --verify --deep --strict --verbose=2 "$APP" 2>&1 | sed 's/^/  /'

# --- notarize -----------------------------------------------------------------
if [[ $NOTARIZE -eq 1 ]]; then
  step "Notarizing (profile $PROFILE; usually 1–5 minutes)"
  ZIP=$WORK/Headlamp.zip
  ditto -c -k --keepParent "$APP" "$ZIP"
  OUT=$WORK/notary.json
  if ! xcrun notarytool submit "$ZIP" "${NOTARY_AUTH[@]}" --wait --output-format json >"$OUT" 2>"$WORK/notary.err"; then
    cat "$WORK/notary.err" >&2
    if grep -qiE 'keychain.*(item|profile)|profile.*(not found|no )' "$WORK/notary.err"; then
      die "notarytool keychain profile '$PROFILE' not found. Create it once with:
  xcrun notarytool store-credentials $PROFILE --apple-id <Apple ID> --team-id <Team ID>
(or --key/--key-id/--issuer for an App Store Connect API key), or set
HEADLAMP_NOTARY_PROFILE to an existing profile. Skip with --no-notarize."
    fi
  fi
  SUB_ID=$(plutil -extract id raw -o - "$OUT" 2>/dev/null || true)
  STATUS=$(plutil -extract status raw -o - "$OUT" 2>/dev/null || true)
  echo "  submission id: ${SUB_ID:-?}  status: ${STATUS:-?}"
  if [[ "$STATUS" != "Accepted" ]]; then
    if [[ -n "$SUB_ID" ]]; then
      echo "  notarization log:" >&2
      xcrun notarytool log "$SUB_ID" "${NOTARY_AUTH[@]}" >&2 || true
    fi
    die "notarization ${STATUS:-failed} (submission ${SUB_ID:-none}). See the log above."
  fi
  xcrun stapler staple "$APP"
  xcrun stapler validate "$APP"
fi

# --- verify -------------------------------------------------------------------
step "Verifying"
codesign --verify --deep --strict "$APP" && echo "  codesign: valid"
codesign -dv "$APP" 2>&1 | grep -E '^(Authority=Developer|TeamIdentifier|Runtime Version|flags)' | sed 's/^/  /' || true
if [[ $NOTARIZE -eq 1 ]]; then
  spctl -a -vv -t exec "$APP" 2>&1 | sed 's/^/  /'
else
  echo "  (not notarized: Gatekeeper will reject this copy on other Macs)"
fi

# --- update files -----------------------------------------------------------------
if [[ $RELEASE -eq 1 ]]; then
  step "Writing signed update files"
  [[ $NOTARIZE -eq 1 ]] || die "--release needs notarization (drop --no-notarize)"
  UPD=src-tauri/target/release/bundle/updater
  rm -rf "$UPD" && mkdir -p "$UPD"
  COPYFILE_DISABLE=1 tar -C "$(dirname "$APP")" -czf "$UPD/Headlamp.app.tar.gz" Headlamp.app
  if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
    export TAURI_SIGNING_PRIVATE_KEY_PATH=${TAURI_SIGNING_PRIVATE_KEY_PATH:-$HOME/.tauri/headlamp-updater.key}
    [[ -f $TAURI_SIGNING_PRIVATE_KEY_PATH ]] || die "no update signing key at $TAURI_SIGNING_PRIVATE_KEY_PATH"
    export TAURI_SIGNING_PRIVATE_KEY_PASSWORD
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$(security find-generic-password -a "$USER" -s headlamp-updater-key-password -w)
  fi
  npx tauri signer sign --app-version "$VERSION" "$UPD/Headlamp.app.tar.gz" >/dev/null
  case "$(uname -m)" in arm64) ARCH=aarch64 ;; *) ARCH=x86_64 ;; esac
  node - "$UPD" "$VERSION" "$REPO" "$ARCH" <<'JS'
const fs = require('fs')
const [dir, version, repo, arch] = process.argv.slice(2)
const manifest = {
  version,
  notes: process.env.HEADLAMP_RELEASE_NOTES || '',
  pub_date: new Date().toISOString(),
  platforms: {
    [`darwin-${arch}`]: {
      signature: fs.readFileSync(`${dir}/Headlamp.app.tar.gz.sig`, 'utf8').trim(),
      url: `https://github.com/${repo}/releases/download/v${version}/Headlamp.app.tar.gz`,
    },
  },
}
fs.writeFileSync(`${dir}/latest.json`, JSON.stringify(manifest, null, 2) + '\n')
JS
  ls -lh "$UPD" | sed 's/^/  /'
fi

# --- install --------------------------------------------------------------------
if [[ $INSTALL -eq 1 ]]; then
  step "Installing to $DEST"
  # Quit every running Headlamp (any location). SIGTERM is handled: it stops
  # extensions and exits cleanly. Fall back to SIGKILL after 5 s.
  pids=$(pgrep -f '/Headlamp\.app/Contents/MacOS/headlamp$' || true)
  if [[ -n "$pids" ]]; then
    echo "  quitting running Headlamp (pid $(echo $pids))"
    kill -TERM $pids 2>/dev/null || true
    for _ in $(seq 50); do
      pgrep -f '/Headlamp\.app/Contents/MacOS/headlamp$' >/dev/null || break
      sleep 0.1
    done
    left=$(pgrep -f '/Headlamp\.app/Contents/MacOS/headlamp$' || true)
    [[ -n "$left" ]] && { echo "  still running, killing $left"; kill -KILL $left || true; sleep 0.3; }
  fi
  # Replace atomically-ish: copy next to the destination, then swap.
  rm -rf "$DEST.new"
  ditto "$APP" "$DEST.new"
  rm -rf "$DEST"
  mv "$DEST.new" "$DEST"
  open "$DEST"
  for _ in $(seq 50); do
    pgrep -f "^$DEST/Contents/MacOS/headlamp\$" >/dev/null && break
    sleep 0.1
  done
  pid=$(pgrep -f "^$DEST/Contents/MacOS/headlamp\$" || true)
  [[ -n "$pid" ]] || die "installed, but Headlamp did not start (try: open $DEST)"
  echo "  running from $DEST (pid $pid)"
fi

step "Done"
