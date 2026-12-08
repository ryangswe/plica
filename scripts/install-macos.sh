#!/bin/bash
# Installs the latest Plica release into /Applications (or ~/Applications if that isn't writable).
#
#   curl -fsSL https://raw.githubusercontent.com/ryangswe/plica/main/scripts/install-macos.sh | bash
#
# Plica isn't notarized by Apple, so a .dmg downloaded in a browser opens with a "could not verify ... free
# of malware" warning. Files that curl downloads aren't marked as downloaded, so this install skips that
# warning. The script checks the .dmg against the SHA-256 GitHub recorded for it before installing.
#
# An update never leaves you without Plica: the new app is copied next to the old one and checked first,
# and if swapping them fails or is interrupted, the old one is put back.
#
# Settings for testing: PLICA_RELEASE_API (the release JSON URL), PLICA_INSTALL_DIR (where Plica.app goes).
#
# Everything is inside main(), called on the last line, so a download of this script that's cut off part
# way runs nothing.
set -euo pipefail

fail() { echo "Plica install: $*" >&2; exit 1; }

tmp=""     # downloads and the mounted .dmg
stage=""   # this run's folder next to Plica.app: new/Plica.app (checked before the swap), old/Plica.app
dir=""     # where Plica.app goes

cleanup() {
  if [ -n "$tmp" ]; then
    if [ -d "$tmp/mnt" ]; then hdiutil detach -quiet "$tmp/mnt" 2>/dev/null || true; fi
    rm -rf "$tmp"
  fi
  [ -n "$stage" ] || return 0
  # Interrupted or failed mid-swap: put the old app back.
  if [ -e "$stage/old/Plica.app" ] && [ ! -e "$dir/Plica.app" ]; then
    if ! mv "$stage/old/Plica.app" "$dir/Plica.app" 2>/dev/null; then
      echo "Plica install: couldn't put your old Plica back; it's at $stage/old/Plica.app" >&2
      return 0 # keep it
    fi
  fi
  if [ -e "$stage/old/Plica.app" ] && ! rm -rf "$stage" 2>/dev/null; then
    echo "Plica install: couldn't remove the old app at $stage/old/Plica.app; you can delete it." >&2
    return 0
  fi
  rm -rf "$stage" 2>/dev/null || true
}

# Whether the Plica being replaced is running (this user's, that exact app; not a dev build or another copy).
running() {
  local exe="$dir/Plica.app/Contents/MacOS/plica"
  pgrep -U "$(id -u)" -qf "^$(printf '%s' "$exe" | sed 's#[][\.*^$+?(){}|]#\\&#g')"
}

main() {
  local api="${PLICA_RELEASE_API:-https://api.github.com/repos/ryangswe/plica/releases/latest}"
  local arch tag name url digest actual

  [ "$(uname -s)" = "Darwin" ] || fail "this script is for macOS; see https://github.com/ryangswe/plica#install"
  case "$(uname -m)" in
    arm64) arch=aarch64 ;;
    x86_64) arch=x64 ;;
    *) fail "unknown processor $(uname -m)" ;;
  esac

  tmp="$(mktemp -d)"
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

  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/mnt" "$tmp/$name" || fail "couldn't open $name"
  [ -d "$tmp/mnt/Plica.app" ] || fail "$name has no Plica.app"

  dir="${PLICA_INSTALL_DIR:-/Applications}"
  if [ -z "${PLICA_INSTALL_DIR:-}" ] && [ ! -w "$dir" ]; then
    dir="$HOME/Applications"
  fi
  mkdir -p "$dir"

  # Copy and check the new app before touching the installed one. The folder is this run's own, on the same
  # disk as Plica.app so the swap is a rename.
  stage="$(mktemp -d "$dir/.plica-install.XXXXXX")" || fail "couldn't write to $dir"
  mkdir -p "$stage/new" "$stage/old"
  ditto "$tmp/mnt/Plica.app" "$stage/new/Plica.app" \
    || fail "couldn't copy Plica into $dir; the installed Plica (if any) is unchanged"
  xattr -dr com.apple.quarantine "$stage/new/Plica.app" 2>/dev/null || true
  codesign --verify --deep --strict "$stage/new/Plica.app" 2>/dev/null \
    || fail "the new app's signature doesn't check out; the installed Plica (if any) is unchanged"

  if running; then
    if [ -z "${PLICA_INSTALL_DIR:-}" ]; then
      echo "Quitting the running Plica..."
      osascript -e 'tell application id "dev.plica.viewer" to quit' >/dev/null 2>&1 || true
      for _ in 1 2 3 4 5 6 7 8 9 10; do running || break; sleep 0.5; done
    fi
    if running; then fail "Plica is still running; quit it (Cmd+Q) and run this again. Nothing was changed"; fi
  fi

  # Swap. If the new app can't be moved in (or the script stops here), cleanup puts the old one back.
  if [ -e "$dir/Plica.app" ]; then
    mv "$dir/Plica.app" "$stage/old/Plica.app" || fail "couldn't replace $dir/Plica.app; it is unchanged"
  fi
  mv "$stage/new/Plica.app" "$dir/Plica.app" || fail "couldn't put the new Plica in place; putting the old one back"

  echo "Installed Plica ${tag#v} in $dir/Plica.app"
}

main "$@"
