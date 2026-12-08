# Changelog

All notable changes to Plica are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.2] - 2026-12-07

### Fixed

- A typo in a hand-edited `settings.json` no longer loses your other settings. Plica used to read a file it
  couldn't parse as empty and save over it; it now leaves the file alone, uses the defaults, and says once
  what's wrong and where. Settings are also saved atomically.
- File → Recent Changes no longer says "No Markdown or text files changed" when it couldn't search everything.
  It now names folders it couldn't open, folders in `recentFolders` it can't use, and how many folders were
  left when its 8-second limit ran out, including when it did find files.
- Opening several files or a folder no longer calls a file Plica couldn't read (no permission, or deleted in the
  meantime) "not text". Those are listed separately with the reason, and so is a folder Plica can't open.
- Open in Editor now says so when the editor couldn't be opened (for example, it was uninstalled), instead of
  only "Opening in …". Showing a file in its folder, opening a new window, Recent Changes and saving the remote
  images setting also say when they fail, and Plica says when it can't watch a file for changes.
- A window that fails to open no longer leaves a placeholder that the next opened file would be sent to.
- macOS install script: a failed update no longer leaves you without Plica. The new app is copied and checked
  next to the old one before they're swapped, and the old one stays if anything fails, including when Plica
  won't quit. The downloads now give up after a time limit instead of hanging.

### Added

- macOS: a one-line install from Terminal (`scripts/install-macos.sh`). It checks the download's SHA-256 and
  installs Plica without the "could not verify … free of malware" warning a browser download gets.

## [0.1.1] - 2026-11-15

### Fixed

- macOS: a downloaded copy of Plica no longer says it's "damaged and can't be opened". The app bundle is now
  signed ad hoc, so macOS offers **Open Anyway** in System Settings → Privacy & Security instead.

## [0.1.0] - 2026-11-14

The first release.

### Added

- Rendered views for Markdown (GitHub style, with Mermaid, alerts, front matter and a table of contents),
  JSON / JSONC / JSON Lines, CSV / TSV, Jupyter notebooks, logs, diffs, Mermaid, SVG and HTML, and highlighted
  source for any other text file. <kbd>Cmd/Ctrl</kbd> + <kbd>/</kbd> toggles the raw source.
- Find in file, zoom, live reload on save, back after following a link to another file.
- Text encoding detection (UTF-16, Windows-1252, Shift_JIS and more), with Reopen with Encoding.
- Remote images blocked until you allow them, once or always.
- Several files or a folder in one window, with a file list on the left; Cmd/Ctrl-click, drag out or right-click
  to give a file its own window.
- File → Recent Changes: Markdown and text files changed this week, newest first.
- Clicking a web link opens it in the browser; `file.md:42` links open the file.
- macOS: native menu bar and tabs, Open Recent, Open in Editor, Default Apps for choosing which file types
  Plica opens, and staying open after the last window closes.

[Unreleased]: https://github.com/ryangswe/plica/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/ryangswe/plica/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/ryangswe/plica/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/ryangswe/plica/releases/tag/v0.1.0
