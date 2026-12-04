#!/usr/bin/env bash
# Build, sign, notarize and (optionally) install Headlamp.
#
#   scripts/build.sh                 build + sign + notarize + staple + verify
#   scripts/build.sh --install       ...then quit the running Headlamp, replace
#                                    /Applications/Headlamp.app and relaunch it
#   scripts/build.sh --no-notarize   skip notarization (local testing only)
#   scripts/build.sh --skip-build    re-sign/notarize the existing bundle
#
# Version: package.json's version (bump with scripts/version.sh). Build number
# (CFBundleVersion): the git commit count; uncommitted changes add "-dirty" to the
# commit shown in the app.
#
# Env: HEADLAMP_SIGN_IDENTITY  codesigning identity (SHA-1 or name); default: the
#                              only "Developer ID Application" identity
#      HEADLAMP_NOTARY_PROFILE notarytool keychain profile (default bv-notary)
# Safe to re-run. Credentials stay in the keychain; nothing secret is printed.
set -euo pipefail
cd "$(dirname "$0")/.."

INSTALL=0 NOTARIZE=1 BUILD=1
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    --no-notarize) NOTARIZE=0 ;;
    --skip-build) BUILD=0 ;;
    -h|--help) sed -n '2,19p' "$0"; exit 0 ;;
    *) echo "unknown option: $a (see --help)" >&2; exit 2 ;;
  esac
done

APP=src-tauri/target/release/bundle/macos/Headlamp.app
ENT=src-tauri/Entitlements.plist
DEST=/Applications/Headlamp.app
BUNDLE_ID=dev.headlamp.launcher
PROFILE=${HEADLAMP_NOTARY_PROFILE:-bv-notary}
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
  if ! xcrun notarytool submit "$ZIP" --keychain-profile "$PROFILE" --wait --output-format json >"$OUT" 2>"$WORK/notary.err"; then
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
      xcrun notarytool log "$SUB_ID" --keychain-profile "$PROFILE" >&2 || true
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
