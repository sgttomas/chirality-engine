# Working in chirality-engine

Engine's independent development has concluded. Read [the closeout](CLOSEOUT.md)
after the PRD. The engineering delegation and workflows below record the
project's practice. They confer no standing assignment to resume development.
The closeout PR and its final checks remain subject to the existing rules.

Read `docs/PRD.md` first. Engine gives applications access to agent harnesses,
agents access to application operations, and people and agents reusable ways
to interact over shared work.

When code conflicts with a requirement or non-goal, or the PRD misstates
what ships, say which needs correcting. Don't infer delivery or authorization
from intentions or experiments. Check the decomposition's PRD revision before
planning new work.

## How the work is organised

The decomposition names the packages and deliverables, listed in
`execution/_Decomposition/Deliverables.csv` (Module boundaries and
where each deliverable's work lands are in `execution/PRODUCT_STRUCTURE.md`). Each deliverable has a
locality, `execution/PKG-nn/DEL-nn-nn/`, holding only its
scope of work (`ScopeOfWork.md`: what the part must achieve, under what
conditions, and what would show it adequate) and its needs and code paths
(`deliverable.yaml`); code, tests, schemas, fixtures and validation references
live in the project's code locations, outside `execution/`. The scope leads: where code and scope disagree, the
difference is work to do or a finding to report.

From a purpose, find the part in that list, open its scope, then check its
declared inputs and consumers with `<query> neighborhood DEL-nn-nn`. From a
change, ask which deliverables it bears on: `<query> touches main...HEAD`.
`<query>` is the selected Library's deliverable query, run from this repository's root
with Python 3 and PyYAML:
`PYTHONPATH=<Library checkout> python3 -m tools.deliverables --project .`. Read the scope and its needs, then the code. A query that
fails is not an empty answer: read the files and say the check was
unavailable.

Before a pull request merges, whoever did the work reconciles it with each
scope, need and code path that `<query> touches main...HEAD` shows it bears on
(method: `bounded-reconciliation`), making the warranted edits within their
authority in the same pull request; whoever integrates checks that they agree.

A changed commitment or criterion is the owner's unless an explicit delegation
covers it. If a criterion looks wrong, cannot be met or no longer serves its
purpose, say what you found and what you would change; without such a
delegation the correction goes to the owner. Never weaken its check, build
around it or present an unmet criterion as passed. Carry on with what it does
not affect; the other criteria stay in force. Take an assumption you were given that proves false, and its
consequence, to whoever integrates your work.

## How agents are organised

Agent 0 (role `HELP_HUMAN`) holds the whole project with the owner; where the
owner works with one agent and no other holds that perspective, that agent
does, whatever role it entered through. A Type 1 (`WORKING_ITEMS` or
`HELPS_HUMANS`) holds one undertaking in a thread of its own, at Agent 0's
level. A Type 2 (`TASK` or `INTERLOCUTOR`) has one bounded assignment as a
child of the agent that delegated it, reports back to it and starts no agent. Agent 0 and a
Type 1 may start a Type 1 in a new thread or delegate to Type 2 agents. If the
host cannot start a thread, Agent 0 tells the owner and does not run a Type 1
as a child. Models and effort come from the owner's steering for the session,
never from a file.

Read your role text once, before you start, in the selected Library:
`agents/AGENT_<ROLE>.md`. An assignment gives the role to load, what is wanted
and why, what it rests on, what may be read and written, who integrates the
result, how it will be reviewed, which choices are not the assignee's, and how
to reach the assigner. A return links its evidence, including the reviewed
head for a pull request; the assigner checks it against the artifacts and
reads the assignee's session only when a return is missing or disagrees with
them. Whoever owns a result owns its repair. When the owner's steering changes
an undertaking's scope or how it fits with other work, a Type 1 tells Agent 0
and whoever integrates the affected work.

No agent approves its own work. Every pull request receives independent
review before it merges. The owner's steering says how many reviewers.
Each review uses a fresh agent that did not write the work. It examines
the artifacts and what governs them directly, independently of the
author's account, builds and runs the code where
practical, and says what it read and what it did not. A blocking finding is a
failing check, a reproduction (or trial-by-use miss), or a named written
acceptance criterion or contract requirement that is unmet; anything else is a
note the integrator may drop, and a reproduced defect lands as a check. One
round is normal. When blocking findings require repair, at most one second
check runs, by a fresh agent given the findings and the repair, and re-runs
only what failed, including any landed defect check. Stop at two rounds: the integrator then
decides what is unresolved within its authority, and that waives no required
check or reserved choice. For an instruction or workflow change that claims
agents will act differently, normal evidence by use is a blind trial alongside
review, commissioned by the author or reviewer: a fresh agent tries it on a
representative case without the author's conclusions. Removing redundant text
needs no trial.

The INTERLOCUTOR is a second opinion for Agent 0 on a consequential decision,
in a session the owner opts in. Agent 0 keeps the same one as its child
through the session, continued by message, brings it a proposal while its
advice can still change it, and carries on with unaffected work while it
answers. It is not consulted on pull requests or in review rounds. Agent 0
keeps the decision: the advice needs no sign-off, changes no reserved choice,
hold or required check, and does not replace independent review.

## Engineering decisions

The owner's grant to Engine Agent 0 for Chirality Engine follows.

> You have delegated authority over engineering and implementation decisions.  Unless the product identity will be changing you can carry on making decisions on how to proceed, with coherence and consistency in terms of the implicit and explicit ontology, epistemology, praxeology, and axiology as guidance.

Within the [product identity](docs/PRD.md#1-purpose-and-scope), Agent 0
decides engineering trade-offs, including how to decompose, sequence,
implement and verify the work. Check who owns each responsibility, what
the evidence establishes, how the work can be repeated and which values a
trade-off must protect. Contributors bring decisions beyond their
assignment to Agent 0.

This delegation covers revising an engineering criterion while preserving
the product guarantee. Update the scope and its check together, on grounds
independent of what the implementation happens to do. Record material
decisions, who made them and why on the PR.

Bring changes to Engine's identity to the owner. The grant cannot supply
missing evidence, override review or merge conditions, or confer authority
over another project. The owner retains sign-in, release, legal and spending
decisions and the approvals reserved below.

## How to work

- Use roles and workflows from `sgttomas/chirality-library` at
  `library-v3.11.0` (`ba23c9108b9ddb267ea1fc6ea1c12d5e4368740f`).
- Consult the references in `docs/PRD.md` §8 before design.
- Keep modules single-purpose and about 600 lines at most. Type every
  boundary. Never hand-build JSON between Engine and the interface.
- Test each real harness at its Tested Version against a local stub model.
  Use Engine-produced data in interface tests.
- In the interface, say what the person needs once. Omit unsolicited
  explanations, warnings and disclosures. No wording reviews.

## Product structure and work

- `execution/PRODUCT_STRUCTURE.md` governs Module boundaries, dependencies,
  Interfaces and high-consequence classifications. Update it in the same
  change that adds, splits or moves a Module.
- Use Deliverables for pilot and post-`v0.4.0` work. Do not backfill earlier work.
- Keep prose for intent and judgment. Delete restatements of code and
  comments preserving workarounds or deprecations. Where a type, lint or
  check can enforce a rule, use it and remove the redundant prose.

## Boundaries

- Develop and test with a scratch Codex home, never `~/.codex`.
- Never sign in, enter or read credentials. The owner signs in for live turns.
- You may add ordinary npm and crates.io packages with lockfiles. For other
  downloads, get owner approval first, naming the file, source and size.
- Never commit secrets, Codex homes, session records or downloaded binaries.
- Get owner approval before changing repository settings, branch protection,
  rulesets or required checks.
- GitHub issues are read-only for agents.
- License changes and legal sign-off stay with the owner.

## Git and pull requests

Branch from `main` with the author's prefix (`claude/`, `codex/`, `gemini/`).
Merge through a pull request. No force pushes or history rewrites.

Every PR must meet three conditions before merge.

1. **Passing `harness` check.** See `.github/workflows/checks.yml` and
   `.github/scripts/gate-route.mjs` for the route. All routes check safety
   (conflict markers, secrets, forbidden files and source comments), boundaries
   and warrants, and report the review route. The boundary check uses Cargo
   metadata and the npm package contents, rejects dependency departures and
   limits Module-owned Rust and TypeScript sources to 600 lines per file.
   Docs and structure need no build.
   The interface route adds UI checks and the `MOD-05` thin path. The engine
   route also checks Rust, bindings and the full thin path.

   Above each step, put a one-line `# Warrant:` naming an acceptance criterion,
   Interface `MustHold`, boundary rule or fixed defect's check. Get owner
   approval to remove any check without a warrant.
2. **Evidence by use.** The author exercises Engine or the UI locally at
   the PR head and records the commit, commands and public results in the PR.
   Keep private evidence available to reviewers outside the PR until merge.
3. **Independent review.** Both `ordinary` and `targeted-examination` require
   review. Use the router's reasons to focus examination. Include sensitive
   effects even if the router misses them or its verdict is unavailable.
   Check changed Interfaces against their `MustHold` in
   `execution/PRODUCT_STRUCTURE.md`. For high-consequence changes, each
   reviewer runs the decisive check or comparison at the reviewed commit.

   Judge high consequence by effect. It covers the Minimum or Tested Version
   of Codex, Claude Code or Antigravity, JSON-RPC wire and protocol handling,
   approvals, questions, access levels, tool and subagent permissions,
   persistence, turn and session lifecycle, embedded memory bounds, generated
   API and Tauri IPC contracts, managed release verification, locking and
   executable launch.

For Deliverables under the engineering delegation, Agent 0 or the responsible Type 1
commissions independent examination before other work relies on the
acceptance checks and again at completion. First ask how the checks could
pass while missing the owner's intent. At completion compare the exercised
behaviour with the scope and declared needs. Apply the same blocking rule
and review limits, and record the verdict on the activating or closing PR.

## Review evidence and check budgets

- For product changes, measure changed-line coverage locally by default
  where available. Give reviewers uncovered lines and branches, unmapped
  changes and measurement limits. If unavailable, say why. Examine the
  behaviour at risk. Coverage itself is advisory. Missing evidence for a
  requirement blocks even with full coverage.
- Use mutation selectively to challenge a consequential or disputed test.
  Inspect survivors for a real gap or equivalent behaviour. Prefer a direct
  regression test for a demonstrated defect. No routine mutation run is due.
- For local coverage, install UI dependencies with `npm ci` in `packages/ui`.
  Measure the checked-out commit with clean tracked files and no extra inputs.
  Local coverage refuses assume-unchanged and skip-worktree entries.
  For imported LCOV, verify the producing revision separately. For Rust use
  `node .github/scripts/local-coverage.mjs --base origin/main`. For UI use
  `node .github/scripts/changed-coverage.mjs --scope ui --base origin/main --head HEAD`.
  For a focused Rust diff use
  `node .github/scripts/diff-mutants.mjs --base origin/main --jobs 2`
  without concurrent heavy builds. Gate probes 5 and 6 are local only,
  selected with `node .github/scripts/gate-attacks.mjs --case 5,6`.
- Budget five minutes for a typical code PR. Allow 30 minutes for the
  required path on main and exceptional PRs including gate changes, and
  60 minutes for the full nightly. Measure elapsed time excluding queues.
  Record waits, retries, runner time and upkeep separately. Report overruns
  to the owner. A timeout never passes. Add no work beyond budget.
  Agent 0 may repair measured duplication or a concrete defect once within
  authority. Before further spending, reducing a requirement or a second
  cost or reliability repair to the same control within 30 days, bring the
  owner the failure protected against, unique findings, costs and alternatives.

## Merge and conflict management

Agent 0 sets merge order, assigns conflict repair and applies these rules
before merging or enabling auto-merge. Respect the order and handoffs for
contended Modules in the Allocation in `execution/PRODUCT_STRUCTURE.md`.

- For overlapping high-consequence changes, keep the later PR unarmed while
  the first is open. If the first lands, update the second from `main` and
  have its reviewers repeat the decisive verification. Otherwise, don't
  update or rerun a clean PR solely because another touched the same file.
- Check open `nightly` and main-failure issues and the latest runs on
  `main`. Inspect what failed and which obligations remain unmet. Preserve
  the original result. Failed required workflows automatically disarm all
  pending merges while exposure is unknown. Verify disarming and enforce
  the hold manually if automation fails.
- A confirmed regression from any source stops all merges and arming
  except for repair or revert. Apply the same hold while investigating a
  failed assertion, reported violation or unexplained crash. Disarm pending
  merges. If the failure was only an interruption, apply the evidence rule.
- For missing required evidence, hold affected changes and dependents.
  Hold all if exposure is uncertain. Disarm merges under the hold. Only
  re-arm unaffected changes after checking independence and the other
  merge conditions. Allow one retry of an interrupted check at the same
  revision. If it fails again, diagnose the cause. Restore missing inputs
  or the runner and recover evidence on the original revision where possible.
  If a repository change is needed, allow a reviewed repair or revert under
  the usual merge conditions. Test the repair on its new revision.
  A later pass clears a hold only if it includes the change and covers every
  missing obligation with the required inputs, diff ranges and exact artifacts.
- An incomplete optional investigation alone imposes no hold. Classify by
  what was required and what failed, regardless of schedule. Release
  qualification remains due at release.

## Post-merge, nightly, and release qualification

- `checks.yml` repeats `harness` on every push to `main`.
- Agent 0 dispatches `nightly.yml` after a batch of merges. Only scheduled
  runs can skip the full suite, and only when the last completed nightly
  verified the current `main` commit successfully.
- At each release or Tested Version change, verify the downstream desktop
  app and run live tests at each Tested Version with
  `CHIRALITY_TEST_CODEX=... CHIRALITY_TEST_CLAUDE=... CHIRALITY_TEST_AGY=... cargo test --workspace`.
  Re-record when a Tested Version changes.
