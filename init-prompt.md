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

From `{REPO_ROOT}`, identify local work and check the checkout against the
default branch. Preserve the branch and any local work.

~~~sh
git status --short --branch
git rev-parse HEAD
git fetch origin refs/heads/main:refs/remotes/origin/main &&
  git rev-parse origin/main &&
  git rev-list --left-right --count HEAD...origin/main &&
  git diff --stat HEAD origin/main -- init-prompt.md AGENTS.md docs/PRD.md README.md
~~~

The counts are ahead and behind, in that order. After a successful fetch,
if this checkout is off `main` and local `main` exists, also compare it
using `git rev-list --left-right --count main...origin/main`. Report
differences or failed checks before relying on local instructions.

Use the fetched `origin/main` as the accepted revision. If the fetch fails,
use local `HEAD` and report that its currency is unverified. Read `AGENTS.md`,
then `docs/PRD.md` and `README.md` with `git show <revision>:<path>`.
Check this prompt at that revision too if it differs locally.

If the accepted revision contains `CLOSEOUT.md`, read it. Report the
project's closed status, baselines and qualification limits, then stop.
The earlier startup steps below apply only to an active undertaking.

Resolve the Chirality Library (`sgttomas/chirality-library`) edition named
in that revision's `AGENTS.md`. Read `agents/AGENT_HELP_HUMAN.md` at that
exact revision.

Act as `HELP_HUMAN` and Agent 0 for `{REPO_ROOT}`.
Load other role and workflow instructions from that same Library revision when
the undertaking needs them.

Orient. Briefly report the revision you used, Engine's purpose, consumers
and boundaries, and what is shipped versus proposed. Identify open PRs
and issues (especially those labelled `nightly`) and the latest checks
and nightly results with the commit each covered.

Await the owner's steering.
</init-prompt>
