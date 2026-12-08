#!/bin/bash
# Tests scripts/install-macos.sh against a local stand-in release (no network): a fresh install, an upgrade,
# and failures (the copy, the signature check, the swap, putting the old app back, an interrupt, Plica still
# running, a cut-off script, an old app that can't be deleted), which must never leave you without Plica.
# macOS only (hdiutil, codesign). Run: bash tests/macos/install-test.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
script="$root/scripts/install-macos.sh"
work="$(mktemp -d)"
fake=""
trap 'if [ -n "$fake" ]; then kill "$fake" 2>/dev/null || true; fi; chmod -R u+w "$work"; rm -rf "$work"' EXIT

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
no_leftovers() { ! compgen -G "$1/.plica-install.*" > /dev/null; }

# run <dir> [stub dir] [script]: the installer into <dir>, with stub commands first on PATH, fed to bash on
# stdin as `curl ... | bash` does. Prints its exit code.
run() {
  local path="$PATH"
  if [ -n "${2:-}" ]; then path="$2:$PATH"; fi
  if PATH="$path" PLICA_RELEASE_API="file://$work/release.json" PLICA_INSTALL_DIR="$1" bash < "${3:-$script}" \
    > "$work/out.txt" 2>&1; then echo 0; else echo $?; fi
}
said() { grep -q "$1" "$work/out.txt"; }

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
# mv works, except moving the new app in. (The single quotes are meant: the stubs expand their arguments.)
# shellcheck disable=SC2016
check "a failed swap fails" test "$(run "$d" "$(stub mv 'case "$1" in */new/Plica.app) exit 1 ;; esac; exec /bin/mv "$@"')")" != 0
check "a failed swap puts the old app back" is_old "$d"
check "a failed swap leaves nothing behind" no_leftovers "$d"

d="$work/putback-fails"; install_old "$d"
# shellcheck disable=SC2016
check "a failed put-back fails" test "$(run "$d" "$(stub mv 'case "$1" in */new/Plica.app|*/old/Plica.app) exit 1 ;; esac; exec /bin/mv "$@"')")" != 0
kept="$(compgen -G "$d/.plica-install.*/old/Plica.app" || true)"
check "a failed put-back keeps the old app" test -n "$kept" -a -f "$kept/Contents/marker"
check "a failed put-back says where the old app is" said "it's at $kept"

d="$work/interrupted"; install_old "$d"
# Ctrl-C while the new app is being moved in.
# shellcheck disable=SC2016
check "an interrupted swap fails" test "$(run "$d" "$(stub mv 'case "$1" in */new/Plica.app) kill -INT $PPID; sleep 1; exit 1 ;; esac; exec /bin/mv "$@"')")" != 0
check "an interrupted swap puts the old app back" is_old "$d"
check "an interrupted swap leaves nothing behind" no_leftovers "$d"

d="$work/cut-off"; install_old "$d"
# A download of the script that stops before its last line (main "$@") runs nothing.
sed '$d' "$script" > "$work/cut.sh"
check "a cut-off script exits" test "$(run "$d" "" "$work/cut.sh")" = 0
check "a cut-off script changes nothing" is_old "$d"
check "a cut-off script leaves nothing behind" no_leftovers "$d"

d="$work/running"; install_old "$d"
# The installed Plica is running. A link to sleep stands in for it (a copy would fail its signature check).
# With PLICA_INSTALL_DIR set the script doesn't try to quit it, so it must refuse.
mkdir -p "$d/Plica.app/Contents/MacOS"
ln -s /bin/sleep "$d/Plica.app/Contents/MacOS/plica"
"$d/Plica.app/Contents/MacOS/plica" 60 &
fake=$!
check "a running Plica stops the install" test "$(run "$d")" != 0
check "a running Plica is said to be running" said "still running"
check "a running Plica's app is unchanged" is_old "$d"
check "a running Plica leaves nothing behind" no_leftovers "$d"
kill "$fake"; wait "$fake" 2>/dev/null || true; fake=""
# Another copy of Plica running elsewhere (a dev build) doesn't count.
mkdir -p "$work/elsewhere/Plica.app/Contents/MacOS"
ln -s /bin/sleep "$work/elsewhere/Plica.app/Contents/MacOS/plica"
"$work/elsewhere/Plica.app/Contents/MacOS/plica" 60 &
fake=$!
check "a Plica running elsewhere doesn't stop the install" test "$(run "$d")" = 0
kill "$fake"; wait "$fake" 2>/dev/null || true; fake=""

d="$work/stuck-old"; install_old "$d"
# An old app this user can't delete (installed by another admin): the update still succeeds and says so,
# and the next update isn't blocked by what was left.
chmod a-w "$d/Plica.app/Contents"
check "an undeletable old app still updates" test "$(run "$d")" = 0
check "an undeletable old app is replaced" is_new "$d"
check "an undeletable old app is mentioned" said "you can delete it"
check "the next update after it works too" test "$(run "$d")" = 0

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed. Last installer output:"
  cat "$work/out.txt"
  exit 1
fi
echo "All install checks passed."
