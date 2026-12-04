---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-01-02
package_id: PKG-01
decomposition_basis: execution/PRODUCT_STRUCTURE.md
project_scope_refs: [SOW-003, SOW-004, SOW-005, SOW-006]
package_objective_refs: [OBJ-001, OBJ-002]
---

# Scope of Work — DEL-01-02 Fast Purpose-Bound PR Gate, Coverage/Mutation & Failing-Main Disarm

## Purpose and Objective Traceability

This deliverable makes `harness`, the one required check, the fast gate that
holds the product's boundaries, contracts and new code on every pull
request, with each step saying what it holds, and stops armed pull requests
from merging onto a failing `main`. Slow live-harness runs stay where they
are.

It serves SOW-003, SOW-004, SOW-005 and SOW-006 under OBJ-001 and OBJ-002
(`execution/PRODUCT_STRUCTURE.md`, §3 Allocation, `PKG-01`). SOW-008 is out of
its scope.

- **OUT-001** — The required job `harness` in `.github/workflows/checks.yml`, extended with the steps the Ontology lists, each carrying a one-line purpose.
- **OUT-002** — Changed-line coverage and diff-scoped mutation testing of new product lines.
- **OUT-003** — A thin-path runner that drives the thin end-to-end path and emits a compact result bound to the commit.
- **OUT-004** — A workflow that disarms auto-merge on every open pull request when `checks.yml` or `nightly.yml` fails on `main`.

## Deliverable Definition — Ontology

**Terms.**

- *Purpose warrant.* One line on a required step naming what it holds: an acceptance criterion (`DEL-nn-nn` and its ID), an Interface's `MustHold` (`IF-NN`), a boundary rule of `execution/PRODUCT_STRUCTURE.md`, or a fixed defect (the check that reproduces it).
- *Gate steps.* The safety scan; the boundary check and the router report of `DEL-01-01`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; in `packages/ui`, `npm run typecheck`, bindings zero-drift (`npm run bindings` leaves no change) and `npm run consumer`; fast unit, contract, property (`proptest`) and statechart tests chosen from the Cargo and npm build graph of what the diff touches; changed-line coverage; diff-scoped mutation testing; the thin-path runner.
- *Fast.* The whole `harness` job on a typical code pull request finishes within its existing 30-minute limit on the hosted runner.
- *Changed product line.* An added or modified line in a file whose home is a Module of `execution/PRODUCT_STRUCTURE.md`, excluding test code.
- *Thin end-to-end path.* One turn on a recorded Codex transcript through `MOD-02` (`Engine` start, thread start, turn to completion), its events through the Tauri adapter `MOD-04` headless, and the interface state of `MOD-05` reduced from those engine-produced events.
- *Armed.* An open pull request with auto-merge enabled.

**Boundary.**

- **CLM-001** — The boundary check and router themselves are `DEL-01-01`'s; this deliverable runs them. Showing that the gate fails on each known attack is `DEL-01-03`'s.
- Live pinned harness tests (Codex, Antigravity, Claude Code) stay on `nightly.yml` and release qualification (SOW-008).
- The required job keeps the name `harness`, so no ruleset or branch protection setting changes. Changing what `harness` runs is a change to a required check, which `AGENTS.md` reserves to the owner's approval; this deliverable lands only with that approval, and corrects `AGENTS.md`'s
  account of what `harness` runs in the same pull request.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Every step of `harness` that can fail the job carries a purpose warrant, and each warrant names an item that exists.
- **REQ-002** — `harness` runs the gate steps the Ontology lists on a code pull request, and on a doc-only pull request runs the safety scan, the boundary check and the router report.
- **REQ-003** — The Rust and interface tests a pull request runs are derived from the Cargo and npm build graph of the files it changes; a change to a crate or package runs the fast tests of everything that depends on it.
- **REQ-004** — A changed product line that no test executes fails the job, naming the file and line. Rust coverage is measured with `cargo-llvm-cov` and interface coverage with `@vitest/coverage-v8`.
- **REQ-005** — A mutant of a changed product line that every test survives fails the job, naming the mutant. Rust mutation testing uses `cargo-mutants` scoped to the diff. Where its measured time does not fit the job's limit, it runs on `main` after merge instead, and a surviving mutant there opens the same failure route as any `main` failure.
- **REQ-006** — The thin-path runner drives the thin end-to-end path and writes a compact result naming the commit and each stage's pass or failure; a broken stage fails the job.
- **REQ-007** — When `checks.yml` or `nightly.yml` fails on `main`, every armed pull request has auto-merge disabled, without waiting for an agent.
- **REQ-008** — The job finishes within its 30-minute limit on a typical code pull request.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: building the boundary check and router (`DEL-01-01`), and proving the gate against attack (`DEL-01-03`), are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — Each failing step of `harness` shows a purpose warrant, and every warrant resolves to an existing criterion, `MustHold`, boundary rule or defect check.
- **AC-002** — A code pull request runs every gate step; a doc-only pull request runs the safety scan, boundary check and router report and nothing that needs a build.
- **AC-003** — A pull request changing only `packages/ui` runs no Rust test, and one changing `crates/engine` runs the fast tests of `MOD-02` to `MOD-05`.
- **AC-004** — A pull request adding a product line that no test executes fails, naming that line.
- **AC-005** — A pull request adding product code whose tests survive a mutant fails, naming the mutant, either in `harness` or, where mutation testing runs after merge, on `main`, with the measured time that decided which reported in the delivering pull request.
- **AC-006** — Breaking any stage of the thin end-to-end path fails the job, and a passing run leaves a result that names the commit.
- **AC-007** — A failure of `checks.yml` or `nightly.yml` on `main` leaves no armed pull request.
- **AC-008** — Bindings that differ from a fresh `npm run bindings` fail the job.
- **AC-009** — The job time of the delivering pull request and of a typical code pull request is within 30 minutes, measured on the hosted runner.
- **AC-010** — The delivering pull request adds no gate-attack regression case and changes neither the boundary check nor the router beyond calling them.

## Production and Verification Method — Praxeology

**Method choices.**

- Coverage and mutation are scoped to the diff, so their cost follows the size of the change, not of the product.
- The disarm workflow runs on GitHub's `workflow_run` completion of `checks` and `nightly` on `main`, with only the permission it needs to disable auto-merge.
- New test-only dependencies (`proptest`, coverage and mutation tools) are added as dev-dependencies or CI-installed tools and pinned; none reaches a shipped artifact.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes each step of `checks.yml` for a purpose warrant and resolves each warrant against the scopes, `execution/PRODUCT_STRUCTURE.md` and the named defect checks.
- **VER-002** — AC-002 and AC-003, executable check: observes the steps and tests that run on pull requests built to touch only docs, only `packages/ui` and only `crates/engine`.
- **VER-003** — AC-004, AC-005 and AC-008, executable check: observes the job's failure and reason on pull requests built with an uncovered line, a surviving mutant and drifted bindings.
- **VER-004** — AC-006, executable check: observes the runner's result on the head commit and its failure with each stage broken in turn.
- **VER-005** — AC-007, executable check: observes the armed state of a test pull request after a failure is forced on `main` of a scratch fork.
- **VER-006** — AC-009, executable check: observes the hosted runner's job duration.
- **VER-007** — AC-010, judgment by the independent reviewer of the delivering pull request: reads its diff against CLM-001.

## Governing Values and Decisions — Axiology

- **AX-001** — *Every check earns its place.* Better is fewer required steps that cannot name what they hold; the target is none. This is never bought by removing a step that holds a criterion, `MustHold` or boundary rule.
- **AX-002** — *Fast enough to run on every change.* Better is a shorter `harness` job. This is never bought by moving a check that holds a `MustHold` off the pull request without a `main` run that fails the same way.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-003 OBJ-002 | REQ-001 | AC-001 | VER-001 | Every failing step's warrant resolves to an item that exists |
| OUT-001 | SOW-003 OBJ-001 | REQ-002 REQ-003 | AC-002 AC-003 | VER-002 | The steps and tests run on doc-only, UI-only and engine pull requests |
| OUT-002 | SOW-004 OBJ-002 | REQ-004 REQ-005 | AC-004 AC-005 | VER-003 | The job fails naming the uncovered line and the surviving mutant |
| OUT-001 | SOW-003 OBJ-001 | REQ-002 | AC-008 | VER-003 | Drifted bindings fail the job (`IF-03`) |
| OUT-003 | SOW-005 OBJ-002 | REQ-006 | AC-006 | VER-004 | Each broken stage fails; a pass names the commit |
| OUT-004 | SOW-006 OBJ-002 | REQ-007 | AC-007 | VER-005 | No pull request is left armed after a forced `main` failure |
| OUT-001 | SOW-003 OBJ-002 | REQ-008 | AC-009 | VER-006 | Hosted runner job durations within 30 minutes |
| OUT-001 | SOW-003 OBJ-002 | REQ-009 CLM-001 | AC-010 | VER-007 | The delivering diff, read against CLM-001 |
