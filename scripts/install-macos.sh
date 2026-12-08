#!/bin/bash
# Installs the latest Plica release into /Applications (or ~/Applications if that isn't writable).
#
#   curl -fsSL https://raw.githubusercontent.com/ryangswe/plica/main/scripts/install-macos.sh | bash
#
# Plica isn't notarized by Apple, so a .dmg downloaded in a browser opens with a "could not verify ... free
# of malware" warning. Files that curl downloads aren't marked as downloaded, so this install skips that
# warning. The script checks the .dmg against the SHA-256 GitHub recorded for it before installing.
#
# Settings for testing: PLICA_RELEASE_API (the release JSON URL), PLICA_INSTALL_DIR (where Plica.app goes).
set -euo pipefail

api="${PLICA_RELEASE_API:-https://api.github.com/repos/ryangswe/plica/releases/latest}"

fail() { echo "Plica install: $*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || fail "this script is for macOS; see https://github.com/ryangswe/plica#install"
case "$(uname -m)" in
  arm64) arch=aarch64 ;;
  x86_64) arch=x64 ;;
  *) fail "unknown processor $(uname -m)" ;;
esac

tmp="$(mktemp -d)"
mnt="$tmp/mnt"
staged="" # the new app, copied next to the old one under another name until it's checked
cleanup() {
  if [ -d "$mnt" ]; then hdiutil detach -quiet "$mnt" 2>/dev/null || true; fi
  if [ -n "$staged" ]; then rm -rf "$staged"; fi
  rm -rf "$tmp"
}
trap cleanup EXIT

echo "Finding the latest Plica release..."
curl -fsSL --connect-timeout 15 --max-time 60 "$api" -o "$tmp/release.json" || fail "couldn't reach GitHub ($api)"

# Pick the .dmg for this Mac: its name, download URL and SHA-256 (JSON parsed with macOS's own JavaScript).
read -r tag name url digest < <(osascript -l JavaScript - "$tmp/release.json" "$arch" <<'JS'
function run(argv) {
  const text = $.NSString.stringWithContentsOfFileEncodingError(argv[0], $.NSUTF8StringEncoding, null).js;
  const release = JSON.parse(text);
  const asset = (release.assets || []).find((a) => a.name.endsWith(`_${argv[1]}.dmg`));
  if (!asset) return "";
  return [release.tag_name, asset.name, asset.browser_download_url, (asset.digest || "").replace(/^sha256:/, "")].join(" ");
}
JS
) || true
[ -n "${url:-}" ] || fail "the latest release has no .dmg for this Mac ($arch)"
[ -n "${digest:-}" ] || fail "GitHub didn't list a SHA-256 for $name, so it can't be checked"

echo "Downloading $name ($tag)..."
curl -fL --progress-bar --connect-timeout 15 --max-time 600 "$url" -o "$tmp/$name" || fail "download failed"
actual="$(shasum -a 256 "$tmp/$name" | cut -d' ' -f1)"
[ "$actual" = "$digest" ] || fail "$name doesn't match the SHA-256 GitHub lists for it; nothing was installed"

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$tmp/$name" || fail "couldn't open $name"
[ -d "$mnt/Plica.app" ] || fail "$name has no Plica.app"

dir="${PLICA_INSTALL_DIR:-/Applications}"
if [ -z "${PLICA_INSTALL_DIR:-}" ] && [ ! -w "$dir" ]; then
  dir="$HOME/Applications"
fi
mkdir -p "$dir"

# Copy and check the new app before touching the installed one, so a failure leaves it as it was.
staged="$dir/.Plica.app.installing"
rm -rf "$staged"
ditto "$mnt/Plica.app" "$staged" || fail "couldn't copy Plica into $dir; the installed Plica (if any) is unchanged"
xattr -dr com.apple.quarantine "$staged" 2>/dev/null || true
codesign --verify --deep --strict "$staged" 2>/dev/null \
  || fail "the new app's signature doesn't check out; the installed Plica (if any) is unchanged"

if [ -z "${PLICA_INSTALL_DIR:-}" ] && pgrep -qx plica; then
  echo "Quitting the running Plica..."
  osascript -e 'tell application id "dev.plica.viewer" to quit' >/dev/null 2>&1 || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -qx plica || break; sleep 0.5; done
  if pgrep -qx plica; then fail "Plica is still running; quit it (Cmd+Q) and run this again. Nothing was changed"; fi
fi

# Swap: move the old app aside, put the new one in place, and put the old one back if that fails.
old="$dir/.Plica.app.old"
rm -rf "$old"
if [ -e "$dir/Plica.app" ]; then
  mv "$dir/Plica.app" "$old" || fail "couldn't replace $dir/Plica.app; it is unchanged"
fi
if ! mv "$staged" "$dir/Plica.app"; then
  if [ -e "$old" ]; then mv "$old" "$dir/Plica.app"; fi
  fail "couldn't put the new Plica in place; the old one is back"
fi
staged=""
rm -rf "$old"

echo "Installed Plica ${tag#v} in $dir/Plica.app"
