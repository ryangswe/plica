# Plica

Cross-platform read-only viewer for Markdown and other dev files (Tauri 2 + TypeScript, no UI framework).
How the code is organized, tested and released: ARCHITECTURE.md.
Maintainers: status, roadmap and product decisions live in the private `plica-docs` repo, cloned next to
this one (`~/Workspace/plica-docs`). If you have it, **read its HANDOFF.md first**; record product decisions in its
PRODUCT.md. Never copy those notes into this repo, which is public.

## Commands

- `npm ci`: install the dependencies
- `npm run tauri dev`: run the desktop app
- `npm run dev`: UI only, in a browser (drag & drop files)
- `npm run typecheck && npm run lint && npm test && npm run test:e2e`: run all of these before committing (the lint finds unhandled promises and missed switch cases)
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path src-tauri/Cargo.toml`
  (also before committing; CI runs both)
- `npm run build`: build the web UI into `dist/` (quick; prints the bundle sizes)
- `npm run tauri build`: installers for the current OS (slow)
- `tests/macos/smoke.sh`: after installing the built .app on a Mac, checks double-click/open flows and
  native tabs (run it when touching window or file-opening code in `lib.rs`)
- Workflow check: `python3 .agent-workflow/check.py`

## Conventions

- Keep it small and fast. Heavy libraries must be lazy-loaded (see how `mermaid` is imported in
  `src/renderers/mermaid.ts`). Check `npm run build` output sizes when adding dependencies.
- File content is untrusted: sanitize HTML with `sanitize()` from `src/lib/sanitize.ts` or use
  `textContent`. Never loosen the CSP in `src-tauri/tauri.conf.json` without a strong reason (the
  e2e preview server mirrors it in `vite.config.ts`, so update both).
- One renderer per file in `src/renderers/`, registered in `index.ts`, with a fixture in `tests/fixtures/`
  and tests in `tests/unit/` and/or `tests/e2e/`.
- Rust lives in `src-tauri/src/lib.rs` plus one module per concern (listed in ARCHITECTURE.md); split out
  another module when a file grows past ~500 lines.
- Update plica-docs/HANDOFF.md (status + roadmap) when you finish something on it, and commit/push that
  repo too.

## Working agreements

- **Never change files on the default branch** (`main`). Branch first (`git checkout -b <slug>`).
  `.agent-workflow/hooks/guard-default-branch.py` blocks edits, `git commit` and pushes to it as a
  backstop, but does not judge other shell writes (`sed -i`, `>>`).
- Stage explicit paths; never `git add .` or a whole directory.
- Product decisions (direction, roadmap, scope) go in plica-docs/PRODUCT.md, as above. Technical
  decisions a later session could plausibly reopen (architecture, contracts, security and privacy
  posture, process and tooling) go here: one line in the auto-loaded index @docs/decisions.md and
  the full entry in its `docs/decisions/<theme>.md`. The index header sets the format and budget.
- **Size the task first, and say which lane in one line.** A *small change* (a few files, easy to
  revert, and no change to a shared contract, security or privacy posture, or product behaviour)
  takes the short lane: branch, change, `/checkpoint`, one `reviewer` pass, then a pull request
  whose description ends with the checkpoint's check records and a `Decision:` line if one was
  made. No plan, no decisions-record entry, no closeout. Anything bigger, or a small change that
  grows, takes the full process.
  A `Decision:` line is promoted to the decisions record only if a later session could reopen it.
- `CLAUDE.md` loads in every session and is capped at 14 KB by the workflow check. Always-on text
  is for a rule every session needs; add some only by cutting some. Procedures go in a skill, area
  rules in `.claude/rules/` with a `paths:` header.

## Owner-only actions

- Merging into `main`.
- Deciding to release. Prepare a version bump only when the owner asks for a release: a push to
  `main` that raises the version creates a draft GitHub Release with installers
  (`.github/workflows/release.yml`). Publishing that draft, which creates the tag, and deleting,
  editing or rebuilding a GitHub Release are the owner's too.
- Changing the repository's settings, secrets or branch rules.

## Review and verification

- Run `/checkpoint` (the `checkpoint` skill) after each step and before asking for a merge.
- **Two strikes:** when the same test, typecheck or build error survives two fix attempts, stop
  patching and ask the `reviewer` agent for a root-cause read before a third attempt.
- Before declaring non-trivial work done, run the `reviewer` agent with fresh context on the task
  and the diff. Passing tests are not proof. Fix the material findings, re-run the checks.
- Reproduce a Critical or Major finding before fixing it, preferably as a failing test. One that
  won't reproduce is recorded as `Unconfirmed: <title> (tried: <what>)` in the pull request, never
  dropped.
- **Bugs already on the default branch:** the fix's PR description carries one `Missed by:` line
  per bug, naming the check that should have caught it, and the fix adds that check (review
  checklist 7).
- Ending a session mid-task, switching topic, or past ~300–400k tokens: run `/handoff` (the
  `handoff` skill), but record the state in plica-docs/HANDOFF.md, not in this public repo. Don't
  let a conversation be the only place work's state lives.
- Weekly, at a handoff, or when `.claude/worktrees/` piles up: run `/gc` (the `gc` skill) to remove
  worktrees and branches whose work is already in the default branch.
- Use the `Explore` agent (cheap, read-only) for searches that would mean reading across many files,
  or to fetch one section of a file too large to read whole. Read a file yourself when you know
  which one you need and it is small enough to read whole.

<!-- Workflow kit (light). `workflow-kit sync` updates the managed files under .claude/; this file
is the repository's own. -->
