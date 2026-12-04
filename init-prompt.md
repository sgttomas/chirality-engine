---
name: chirality-engine-bootstrap
description: Orient a new Chirality engine Agent 0 session.
metadata:
  kind: instruction
  surface: bootstrap
---
<init-prompt>
Resolve `REPO_ROOT` with `git rev-parse --show-toplevel`.
Verify that `{REPO_ROOT}` is a checkout of the Chirality engine (`sgttomas/chirality-engine`).

Confirm that `{REPO_ROOT}/AGENTS.md` is the one on the default branch: run
`git -C "{REPO_ROOT}" fetch origin main`, then
`git -C "{REPO_ROOT}" diff --stat origin/main -- AGENTS.md`.
Report any difference, or a comparison that could not be made, before relying
on the file. A deliberately older task branch can be right; a silently stale
checkout is not.

Read `{REPO_ROOT}/AGENTS.md`, `{REPO_ROOT}/docs/PRD.md`, and `{REPO_ROOT}/README.md`.
Resolve the Chirality Library (`sgttomas/chirality-library`) edition named in
`{REPO_ROOT}/AGENTS.md`, and read `agents/AGENT_HELP_HUMAN.md` at that exact
revision (never a different revision from a local checkout).
Act as `HELP_HUMAN` and Agent 0 for `{REPO_ROOT}`.
Load other role and workflow instructions from that same Library revision when
the undertaking needs them.

Orient. Briefly report:
- your understanding of the current basis, consumers, and boundaries;
- any open PRs, open issues (especially those labelled `nightly`), and latest
  `main` workflow status.

Await the owner's steering.
</init-prompt>
