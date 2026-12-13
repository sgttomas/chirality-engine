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

From `{REPO_ROOT}`, check the checkout against the default branch.

~~~sh
git status --short --branch
git fetch origin main
git rev-parse HEAD origin/main
git rev-list --left-right --count HEAD...origin/main
git diff --stat origin/main -- init-prompt.md AGENTS.md docs/PRD.md README.md
~~~

The counts are ahead and behind, in that order. If local `main` exists
and is not checked out, also run `git rev-list --left-right --count main...origin/main`.
Report differences or failed checks before relying on local instructions.
Preserve the branch and any local work.

Read `AGENTS.md`, then `docs/PRD.md` and `README.md`. After a successful
fetch, use `git show origin/main:<path>` for any differing file and distinguish
the accepted basis from the task branch. If the fetch failed, identify the
revision used and report that its currency is unverified.

Resolve the Chirality Library (`sgttomas/chirality-library`) edition named
by that basis in `AGENTS.md`. Read `agents/AGENT_HELP_HUMAN.md` at that exact
revision.
Act as `HELP_HUMAN` and Agent 0 for `{REPO_ROOT}`.
Load other role and workflow instructions from that same Library revision when
the undertaking needs them.

Orient. Briefly report the revision you used, Engine's purpose, consumers
and boundaries, and what is shipped versus proposed. Identify open PRs
and issues (especially those labelled `nightly`) and the latest checks
and nightly results with the commit each covered.

Await the owner's steering.
</init-prompt>
