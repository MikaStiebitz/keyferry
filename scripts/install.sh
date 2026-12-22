#!/bin/bash
# Builds, signs and installs Keyferry for the current user.
#   scripts/install.sh [--claude] [--codex]
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
stage="$repo/target/stage"
app="$stage/Keyferry.app"
fail() { echo "✗ $*" >&2; exit 1; }

command -v cargo >/dev/null || fail "Rust fehlt. Installieren mit: brew install rust"
command -v swift >/dev/null || fail "Xcode oder die Command Line Tools fehlen."
[[ -d "/Applications/Google Chrome.app" ]] || fail "Google Chrome fehlt in /Applications."

echo "Baue Keyferry …"
cargo build --release --quiet --manifest-path "$repo/Cargo.toml" --target-dir "$repo/target"
swift build --configuration release --quiet --package-path "$repo/app"

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$repo/target/release/keyferry" "$stage/keyferry"
cp -R "$repo/extension" "$repo/skills" "$stage/"
cp "$repo/app/.build/release/Keyferry" "$app/Contents/MacOS/Keyferry"
cp "$repo/app/Info.plist" "$app/Contents/Info.plist"
cp "$repo/assets/Keyferry.icns" "$app/Contents/Resources/Keyferry.icns"

identities="$(security find-identity -v -p codesigning)"
find_identity() { sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"$1.*/\1/p" <<<"$identities" | head -n 1; }
identity="${KEYFERRY_SIGN_IDENTITY:-}"
[[ -n "$identity" ]] || identity="$(find_identity 'Developer ID Application')"
[[ -n "$identity" ]] || identity="$(find_identity 'Apple Development')"

args=(setup --from "$stage")
if [[ -z "$identity" ]]; then
  echo "! Kein Signaturzertifikat gefunden. Der Schlüsselbund fragt dann nach jedem neuen Build erneut nach." >&2
  identity="-"
  args+=(--allow-adhoc)
fi
codesign --force --options runtime --identifier dev.keyferry --sign "$identity" "$stage/keyferry"
codesign --force --options runtime --sign "$identity" "$app"
codesign --verify --strict "$stage/keyferry" "$app"

[[ -z "${KEYFERRY_BUILD_ONLY:-}" ]] || { echo "✓ Gebaut und signiert: target/stage"; exit 0; }
exec "$stage/keyferry" "${args[@]}" "$@"
