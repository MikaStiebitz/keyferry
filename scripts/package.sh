#!/bin/bash
# Builds a package that installs without Xcode and Rust.
#   scripts/package.sh <address the package will be downloaded from>
# Upload all files from target/package to that address.
#
# With KEYFERRY_TEAM (the ID of a paid Apple developer team) the app is signed with a Developer ID
# and sent to Apple for a check, so it opens without a warning once that is done. That goes through Xcode, which only has to be
# signed in to the team: no certificate, password or API key needed.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
address="${1:?The address is missing, for example https://example.com/keyferry}"
out="$repo/target/package"
work="$repo/target/signing"
app="$repo/target/stage/Keyferry.app"
team="${KEYFERRY_TEAM:-}"

# Signed without a certificate, so no name ends up in it. Xcode replaces that signature below.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
KEYFERRY_BUILD_ONLY=1 KEYFERRY_SIGN_IDENTITY=- "$repo/scripts/install.sh"
if grep -rlF "$HOME" "$repo/target/stage"; then
  echo "✗ These files contain the path of your home folder." >&2
  exit 1
fi

if [[ -n "$team" ]]; then
  rm -rf "$work"
  archive="$work/Keyferry.xcarchive"
  mkdir -p "$archive/Products/Applications"
  ditto "$app" "$archive/Products/Applications/Keyferry.app"
  value() { plutil -extract "$1" raw "$app/Contents/Info.plist"; }
  plist() { plutil "$@" >/dev/null; }
  info="$archive/Info.plist"
  plist -create xml1 "$info"
  plist -insert ArchiveVersion -integer 2 "$info"
  plist -insert Name -string Keyferry "$info"
  plist -insert SchemeName -string Keyferry "$info"
  plist -insert CreationDate -date "$(date -u +%FT%TZ)" "$info"
  plist -insert ApplicationProperties -dictionary "$info"
  plist -insert ApplicationProperties.ApplicationPath -string Applications/Keyferry.app "$info"
  plist -insert ApplicationProperties.Architectures -json "[\"$(uname -m)\"]" "$info"
  plist -insert ApplicationProperties.CFBundleIdentifier -string "$(value CFBundleIdentifier)" "$info"
  plist -insert ApplicationProperties.CFBundleShortVersionString -string "$(value CFBundleShortVersionString)" "$info"
  plist -insert ApplicationProperties.CFBundleVersion -string "$(value CFBundleVersion)" "$info"
  plist -insert ApplicationProperties.SigningIdentity -string "Apple Development" "$info"
  plist -insert ApplicationProperties.Team -string "$team" "$info"
  options="$work/options.plist"
  plist -create xml1 "$options"
  plist -insert method -string developer-id "$options"
  plist -insert destination -string upload "$options"
  plist -insert signingStyle -string automatic "$options"
  plist -insert teamID -string "$team" "$options"

  echo "Sending the app to Apple …"
  xcodebuild -exportArchive -archivePath "$archive" -exportPath "$work/upload" -exportOptionsPlist "$options" \
    -allowProvisioningUpdates >"$work/upload.log" 2>&1 || { tail -n 20 "$work/upload.log" >&2; exit 1; }
  echo "Apple is checking it. This takes minutes, for the first app of a team also hours."
  patience=$((SECONDS + ${KEYFERRY_PATIENCE:-900}))
  until xcodebuild -exportNotarizedApp -archivePath "$archive" -exportPath "$work/checked" >"$work/check.log" 2>&1; do
    grep -q "is processing" "$work/check.log" || { tail -n 20 "$work/check.log" >&2; exit 1; }
    ((SECONDS < patience)) || break
    sleep 20
  done
  if [[ -d "$work/checked/Keyferry.app" ]]; then
    app="$work/checked/Keyferry.app"
    xcrun stapler validate -q "$app"
    spctl --assess --type execute "$app"
  else
    # Exactly the copy that Apple has. macOS asks Apple about it at the first start,
    # so the warning goes away by itself as soon as the check is done.
    echo "Apple is not done yet. The package contains the signed app that Apple is checking."
    app="$(echo "$archive"/Submissions/*/Keyferry.app)"
    codesign --verify --deep --strict "$app"
  fi
fi

rm -rf "$out"
mkdir -p "$out"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$out/Keyferry.zip"

# The window with the app and the Applications folder.
tools="$repo/target/dmg-tools"
[[ -x "$tools/bin/dmgbuild" ]] || { python3 -m venv "$tools" && "$tools/bin/pip" install --quiet --disable-pip-version-check dmgbuild==2.0.0; }
"$tools/bin/dmgbuild" -s "$repo/assets/dmg/settings.py" -D "here=$repo/assets/dmg" -D "app=$app" Keyferry "$out/Keyferry.dmg" >/dev/null

sum="$(shasum -a 256 "$out/Keyferry.zip" | cut -d ' ' -f 1)"
sed -e "s|@ADDRESS@|${address%/}|" -e "s|@NAME@|Keyferry.zip|g" -e "s|@SUM@|$sum|" -e "s|@ARCH@|$(uname -m)|g" \
  "$repo/scripts/get.sh" > "$out/install.sh"
echo "✓ Package: target/package"
echo "  Install with: curl -fsSL ${address%/}/install.sh | bash"
