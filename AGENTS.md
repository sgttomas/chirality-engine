# Working in chirality-engine

Read `docs/PRD.md` first. It says what the engine and the parts applications
build on are for, what they must do, and what they must not become. When the
PRD and the code disagree, either the code is wrong or the PRD needs changing:
say which.

## How to work

- Roles and shared workflows come from the Chirality Library
  (`sgttomas/chirality-library`). The selected revision is `main` at commit
  `2431c57f946134dd93f19ae9a32696e46fc7634b`, chosen for the methodology pilot
  ahead of the next edition; changing it is a deliberate change.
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
- Pilot and post-`v0.4.0` work is carried in Deliverables:
  `execution/PKG-nn/DEL-nn-nn/` holds its `ScopeOfWork.md` (what it must
  achieve and what shows it is adequate) and `deliverable.yaml` (its needs and
  code paths). The scope leads; code is measured against it. Work before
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
   the PR and is kept where reviewers can read it until merge. For a change
   to an instruction or workflow that claims agents will act differently,
   evidence by use is a blind trial: a fresh agent carries out the changed
   instruction on a representative case with none of the author's
   conclusions. Removing redundant text needs no trial.
3. **Independent review:** Every PR is reviewed before merge; no agent approves
   its own work. The owner's session steering sets reviewer count and model
   diversity. A change to a Module's Interface is examined against what that
   Interface says `MustHold` in `execution/PRODUCT_STRUCTURE.md`. For
   high-consequence changes — judged by effect, not file alone: any harness's
   Minimum or Tested Version (Codex, Claude Code and Antigravity alike) or
   JSON-RPC wire/protocol handling, approvals/questions/access levels or
   tool/subagent permission boundaries, persistence/turn-session lifecycle or
   embedded memory bounds, generated API/Tauri IPC contracts, or managed
   release verification, locking or executable launch — each reviewer runs the
   decisive check or comparison themselves at the reviewed commit rather than
   relying on the author's record.

**Findings and rounds.** A blocking finding is a failing check, a reproduction
(or a miss in trial by use), or a named written acceptance criterion or
contract requirement that is unmet. Anything else is a note the integrator may
drop. A reproduced defect lands as a check. One review round is normal. When
blocking findings need repair, at most one second check runs, by a fresh
reviewer given the earlier findings and the repair; it re-runs only what
failed, including confirming any landed defect check, and does not re-read the
whole change. After two rounds, unresolved findings go to whoever integrates
the work to decide within its authority; ending the rounds waives no required
check and no choice reserved to the owner.

INTERLOCUTOR is not consulted on PRs or review rounds; it remains a seldom-used
second opinion for Agent 0 on consequential decisions.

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
