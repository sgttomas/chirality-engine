# Working in chirality-engine

Read `docs/PRD.md` first. It says what the engine and the parts applications
build on are for, what they must do, and what they must not become. When the
PRD and the code disagree, either the code is wrong or the PRD needs changing:
say which.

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

No agent approves its own work. Every pull request is reviewed before it
merges; the only exception is the one the project's verification rules state
for ordinary within-boundary code pull requests under an owner-accepted gate.
The owner's steering says how many reviewers. Each review uses a fresh agent
that did not write the work, examines the artifacts and what governs them
directly and not the author's account, builds and runs the code where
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

## How to work

- Roles and shared workflows come from the Chirality Library
  (`sgttomas/chirality-library`). The selected edition is tag
  `library-v3.8.0` (commit `535a3b299f499eb42656f482530d97f18b4eafb2`);
  changing it is a deliberate change.
- Learn from the references in `docs/PRD.md` before designing a part. T3 Code is
  the pattern; v4 is mostly what not to do.
- Keep modules small and single-purpose (about 600 lines at most). Types at
  every boundary; nothing crosses between engine and interface as hand-built
  JSON.
- Test what each harness really does: engine tests run its real runtime at
  its Tested Version against a local stub model; interface tests use data the
  engine produced.
- Interface text: say what the person needs, once. No explanatory text,
  warnings or disclosures they did not ask for. No reviews of wording.

## Product structure and work

- `execution/PRODUCT_STRUCTURE.md` names the product's Modules, the Interfaces
  each publishes and what must hold across them, and where each Deliverable's
  work lands. It is the one source for Module boundaries, dependency order and
  which code is high-consequence. Correct it in the change that adds, splits or
  moves a Module.
- Pilot and post-`v0.4.0` work is carried in Deliverables; work before
  `v0.4.0` is not backfilled.
- Keep prose to judgment and meaning: intent, scopes and product structure,
  stated short. Delete prose that repeats the code, and comments that record a
  workaround or deprecation for later agents to imitate. Where a rule can be
  enforced by a type, lint or check, enforce it there and delete the prose.

## Boundaries

- Development and tests use a scratch Codex home, never `~/.codex`.
- No agent signs in, enters or reads a credential. Live model turns need the
  owner's own sign-in.
- Ordinary packages from npm and crates.io may be added and are pinned in the
  lockfiles. Any other download (a binary, an archive) needs the owner's yes,
  naming the file, source and size.
- Do not commit secrets, Codex homes, session records or downloaded binaries.
- Any change to repository settings, branch protection, rulesets, or required
  checks requires the owner's approval first.
- Agents may read GitHub issues but never write them: no opening, commenting,
  labelling, reopening or closing.

## Git and pull requests

Branch from `main` with a prefix naming the author (`claude/`, `codex/`,
`gemini/`). Merge through a pull request. No force pushes or history rewrites.

Pull requests are change records, not test gates. Before a PR merges, three
things are required:

1. **Required check (`harness` in `.github/workflows/checks.yml`):**
   `.github/scripts/gate-route.mjs` gives each change one route. Every route
   runs the safety scan (merge conflict markers; forbidden files and secrets:
   credentials, API tokens, private keys, `.env` files, Codex homes, session
   records, binaries; the core-layering check: until `crates/core/src/` has a
   tracked `.rs` file, no tracked `.rs` file in `crates/engine/src/` outside
   `lib.rs`, `assignment/`, or `testkit/`, and from then on none in
   `crates/core/src/` outside `testkit/`, imports or references `assignment`,
   and at least 16 such files are checked; source comments in tracked Rust, TypeScript and JavaScript
   carry no deferral marker, reasonless suppression, commented-out code or
   workflow reference, and Rust lint attributes give a `reason`), the
   boundary check, the router report and the warrant check.
   Docs (root `*.md`, `LICENSE*`, `docs/**/*.md`, Markdown and YAML under
   `execution/PKG-*/`) and `execution/PRODUCT_STRUCTURE.md` run nothing more.
   Code only under `packages/ui` (outside the generated bindings, their
   generator, the manifests and the files Rust tests read) adds the interface
   install, typecheck, tests with changed-line coverage, the consumer check
   and the thin path's `MOD-05` stage, and no Rust step. Any other change runs
   all of these and clippy (failing on its changed lines), the fast Rust tests
   of every crate the change reaches with changed-line coverage, bindings
   zero-drift and the whole thin path (`thin-path.mjs --stage all`).
   Diff-scoped mutation testing runs in `checks.yml`'s `mutation` job on each
   push to `main` that takes a Rust route; run
   `node .github/scripts/diff-mutants.mjs --base origin/main --jobs 2`, alone
   and never beside another heavy build, before opening a pull request that
   changes Rust product code, and
   `node .github/scripts/local-coverage.mjs --base origin/main` to measure
   Rust changed-line coverage in `harness`'s order. Every step names in one line
   what it holds (`# Warrant:` above it): an acceptance criterion, an
   Interface's `MustHold`, a boundary rule, or a fixed defect's check;
   `warrant-check.mjs` fails a step without one. A check that names none is
   removed, with the owner's approval.
2. **Evidence by use:** The author exercises the engine or UI locally at the
   head commit and records that commit, the commands run, and safe-to-publish
   outputs in the PR. This repository is public; private evidence stays out of
   the PR and is kept where reviewers can read it until merge.
3. **Independent review**, as `## How agents are organised` states, with no
   exception for any route. A change to a Module's Interface is examined
   against what that
   Interface says `MustHold` in `execution/PRODUCT_STRUCTURE.md`. For
   high-consequence changes — judged by effect, not file alone: any harness's
   Minimum or Tested Version (Codex, Claude Code and Antigravity alike) or
   JSON-RPC wire/protocol handling, approvals/questions/access levels or
   tool/subagent permission boundaries, persistence/turn-session lifecycle or
   embedded memory bounds, generated API/Tauri IPC contracts, or managed
   release verification, locking or executable launch — each reviewer runs the
   decisive check or comparison themselves at the reviewed commit rather than
   relying on the author's record.

## Merge and conflict management

These rules bind both merging and arming auto-merge:

- Agent 0 manages landing order and assigns conflict repair. A PR that merges
  cleanly is not updated or re-run merely because another PR touched the same
  file, **except** for overlapping high-consequence changes: while an earlier
  PR touching the same high-consequence area is open or armed, the later PR
  stays unarmed; once an earlier overlapping change lands on `main`, the later
  PR takes `main` and its reviewers repeat the decisive verification before it
  merges or is armed.
- **Failing `main` comes first:** Before merging or arming auto-merge, Agent 0
  checks open `nightly` / main-failure issues and the latest runs on `main`
  (absence of an issue does not prove `main` passed). A failing `main` is
  repaired or reverted before anything else merges or is armed, and
  already-armed PRs are disarmed (`disarm-on-main-failure.yml` does this as
  soon as `checks.yml` or `nightly.yml` fails on `main`). Only the repairing
  PR may merge.

## Post-merge, nightly, and release qualification

- `.github/workflows/checks.yml` (`harness`) runs again on every push to `main`
  and opens or updates a `nightly`-labelled issue if it fails on `main`.
- `.github/workflows/nightly.yml` runs the full suite
  (`cargo test --workspace --locked`, and in `packages/ui`: `npm ci`,
  `npm run typecheck`, `npm test`, `npm run consumer`) on `main` nightly and on
  Agent 0's dispatch after a batch of merges. A scheduled run is skipped
  **only** when the most recently finished `nightly.yml` run on `main` passed
  at `main`'s current head (a pass followed by a failure at the same head does
  not skip; manual dispatch never skips). A failure opens or reopens a
  `nightly`-labelled issue naming the commit and run URL.
- Live harness tests at each Tested Version (`CHIRALITY_TEST_CODEX=...`,
  `CHIRALITY_TEST_CLAUDE=...`, `CHIRALITY_TEST_AGY=... cargo test --workspace`),
  re-recording when a harness's Tested Version changes, and downstream desktop
  app verification run once per release or Tested Version change, not per PR.
