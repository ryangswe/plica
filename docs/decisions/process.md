# Decisions — Process & tooling

Full rationale for this theme's decisions, newest first. The lean, auto-loaded index is
`docs/decisions.md`.

---

## 2026-12-08 — Adopted the workflow kit: decisions record, review gates and the workflow check

**Status:** live, indexed

**Context.** The owner's other repositories already use the kit, and its review checklists, checklist 7
in particular, never reached plica. Plica is a small project maintained by one person, so the light level fits.

**Decision.** The repository uses the workflow kit (github.com/ryangswe/agent-workflow, formerly
claude-workflow): a committed `.claude/` with agents and skills, a branch guard, this decisions
record, and `.agent-workflow/check.py` keeping them consistent. The kit's managed files are updated
with `workflow-kit sync`; `CLAUDE.md` and these docs are the repository's own. On 2026-12-10 a sync
moved the kit's own files (its lock, config, hooks, check, gc script and review checklists) from
`.claude/` to `.agent-workflow/`; the agents, skills, rules and settings stay in `.claude/`.

**Rejected.** The full level, which adds planning agents and orchestration rules that a
small project worked on by one session at a time doesn't need.
