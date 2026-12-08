#!/bin/bash
# Tests scripts/install-macos.sh against a local stand-in release (no network): a fresh install, an upgrade,
# and failures in the copy, the signature check and the swap, which must leave the installed app as it was.
# macOS only (hdiutil, codesign). Run: bash tests/macos/install-test.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
script="$root/scripts/install-macos.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

case "$(uname -m)" in arm64) arch=aarch64 ;; *) arch=x64 ;; esac

# A tiny ad-hoc-signed Plica.app inside a .dmg, and a release JSON that points at it with its SHA-256.
app="$work/src/Plica.app"
mkdir -p "$app/Contents/MacOS"
printf '#!/bin/sh\necho new\n' > "$app/Contents/MacOS/plica"
chmod +x "$app/Contents/MacOS/plica"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>plica</string>
  <key>CFBundleIdentifier</key><string>dev.plica.installtest</string>
  <key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
codesign --force -s - "$app" 2>/dev/null
dmg="$work/Plica_9.9.9_$arch.dmg"
hdiutil create -quiet -srcfolder "$work/src" -volname Plica -format UDZO "$dmg"
sum="$(shasum -a 256 "$dmg" | cut -d' ' -f1)"
printf '{"tag_name":"v9.9.9","assets":[{"name":"%s","browser_download_url":"file://%s","digest":"sha256:%s"}]}' \
  "$(basename "$dmg")" "$dmg" "$sum" > "$work/release.json"

failures=0
check() { # check <description> <command...>
  if "${@:2}"; then echo "ok   $1"; else echo "FAIL $1"; failures=$((failures + 1)); fi
}

# An "installed" old Plica, marked so we can tell it apart from the new one.
install_old() {
  rm -rf "$1/Plica.app"
  mkdir -p "$1/Plica.app/Contents"
  echo old > "$1/Plica.app/Contents/marker"
}
is_old() { [ -f "$1/Plica.app/Contents/marker" ]; }
is_new() { [ -x "$1/Plica.app/Contents/MacOS/plica" ] && ! is_old "$1"; }
no_leftovers() { [ ! -e "$1/.Plica.app.installing" ] && [ ! -e "$1/.Plica.app.old" ]; }

# run <dir> [stub dir]: the installer into <dir>, with stub commands first on PATH. Prints its exit code.
run() {
  local path="$PATH"
  if [ -n "${2:-}" ]; then path="$2:$PATH"; fi
  if PATH="$path" PLICA_RELEASE_API="file://$work/release.json" PLICA_INSTALL_DIR="$1" bash "$script" \
    > "$work/out.txt" 2>&1; then echo 0; else echo $?; fi
}

stub() { # stub <name> <body>: a command that runs <body> before (or instead of) the real one
  mkdir -p "$work/stubs-$1"
  printf '#!/bin/bash\n%s\n' "$2" > "$work/stubs-$1/$1"
  chmod +x "$work/stubs-$1/$1"
  echo "$work/stubs-$1"
}

d="$work/fresh"
check "fresh install succeeds" test "$(run "$d")" = 0
check "fresh install puts the new app in place" is_new "$d"
check "fresh install leaves nothing behind" no_leftovers "$d"

d="$work/upgrade"; install_old "$d"
check "upgrade succeeds" test "$(run "$d")" = 0
check "upgrade replaces the old app" is_new "$d"
check "upgrade leaves nothing behind" no_leftovers "$d"

d="$work/copy-fails"; install_old "$d"
check "a failed copy fails" test "$(run "$d" "$(stub ditto 'exit 1')")" != 0
check "a failed copy keeps the old app" is_old "$d"
check "a failed copy leaves nothing behind" no_leftovers "$d"

d="$work/sign-fails"; install_old "$d"
check "a bad signature fails" test "$(run "$d" "$(stub codesign 'exit 1')")" != 0
check "a bad signature keeps the old app" is_old "$d"
check "a bad signature leaves nothing behind" no_leftovers "$d"

d="$work/swap-fails"; install_old "$d"
# mv works, except putting the new app in place. (The single quotes are meant: the stub expands $1.)
# shellcheck disable=SC2016
check "a failed swap fails" test "$(run "$d" "$(stub mv 'case "$1" in *.installing) exit 1 ;; esac; exec /bin/mv "$@"')")" != 0
check "a failed swap puts the old app back" is_old "$d"
check "a failed swap leaves nothing behind" no_leftovers "$d"

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed. Last installer output:"
  cat "$work/out.txt"
  exit 1
fi
echo "All install checks passed."
