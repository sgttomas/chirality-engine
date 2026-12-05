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
from merging onto a failing `main`. Live supplier qualification stays on
release and pin updates.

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
- *Route.* The set of gate steps a pull request runs, chosen from the files it changes:
  - *doc route*: only root `*.md`, `LICENSE*`, `docs/**/*.md`, or Markdown and YAML under `execution/PKG-*/`. Runs the safety scan, the boundary check and the router report, and nothing that needs a build.
  - *structure route*: the doc route's files plus `execution/PRODUCT_STRUCTURE.md`, and nothing else. Runs the doc route's steps and the gate-attack suite once `DEL-01-03` adds it; this deliverable adds no Rust or interface build for it.
  - *interface route*: code changes only under `packages/ui`, none of them in `packages/ui/src/engine/bindings/`, `packages/ui/src/testing/engine-data/` or to `packages/ui/src/engine/types.ts`, `packages/ui/src/engine/commands.ts`, `packages/ui/scripts/bindings-index.mjs`, `packages/ui/package.json` or `packages/ui/package-lock.json`. Runs the doc route's steps, `npm run typecheck`, the interface tests with changed-line coverage, `npm run consumer`, and the thin-path runner's `MOD-05` stage on recorded engine data. Runs no Rust step: no `cargo clippy`, Rust test, Rust coverage, Rust mutation or `npm run bindings`.
  - *engine route*: any other change, including one under `crates/`, `.github/`, `Cargo.toml`, `Cargo.lock`, `packages/ui/src/engine/bindings/` or `packages/ui/src/engine/types.ts`; one to the bindings generator `packages/ui/scripts/bindings-index.mjs`; one to the interface's dependency manifests `packages/ui/package.json` and `packages/ui/package-lock.json`, as to `Cargo.toml` and `Cargo.lock`; and one to a file a Rust test reads (`packages/ui/src/engine/commands.ts` for `IF-07`, `packages/ui/src/testing/engine-data/`). A pair that cannot be read, or none (a dispatch), takes this route. Runs every gate step.
- *Gate steps.* The safety scan, its source-comment check included; the boundary check and the router report of `DEL-01-01`; `cargo clippy --workspace --all-targets --locked`, failing on any error and on any warning at a line the change adds or modifies (warnings a newer toolchain finds in lines a change leaves alone are listed, not failed); in `packages/ui`, `npm run typecheck` and `npm run consumer`; bindings zero-drift (`npm run bindings` leaves no change), run whenever a change touches `crates/engine/` or a crate it depends on, the workspace manifests, `packages/ui/src/engine/bindings/`, `packages/ui/src/engine/types.ts`, the bindings generator `packages/ui/scripts/bindings-index.mjs` or `packages/ui/package.json`, and when there is no pair; fast unit, contract, property (`proptest`) and statechart tests chosen from the Cargo and npm build graph of what the diff touches; changed-line coverage; diff-scoped mutation testing; the thin-path runner.
- *Source-comment check.* The safety scan's reading of the comments in every tracked Rust, TypeScript and JavaScript file, outside the paths its exclusion list (`.github/scripts/comment-exclusions.mjs`) names. A comment fails it by carrying a deferral or workaround marker (`TODO`, `FIXME`, `HACK`, `XXX`, `WORKAROUND`, `DEPRECATED`), a suppression directive without its reason (`eslint-disable` without `-- <reason>`, `@ts-ignore`, `@ts-expect-error` or `@ts-nocheck` alone), commented-out code outside doc comments, or a workflow or session reference (`PR #n`, `DEL-nn-nn`, `SOW-nnn`, a review round, narration of the author's own session); each `allow(...)` or `expect(...)` clause of a Rust lint attribute without a non-empty `reason = "..."` fails it too. JSX text and string, template and regular-expression text are not comments; a template's `${...}` is code. A `Warrant:` line in a file under `.github/` is check metadata, not a reference.
- *Fast.* The `harness` job on a typical code pull request finishes in at most 5 minutes of wall time on the hosted runner. The job's 30-minute limit stays as a hard stop.
- *Changed product line.* An added or modified executable line in a file whose home is a Module of `execution/PRODUCT_STRUCTURE.md`, excluding test code (`*_tests.rs`, `tests.rs` and `#[cfg(test)]` items in Rust, which the structure keeps in their Module) and files with no executable line, such as the type declarations in `packages/ui/src/engine/bindings/`. Test code the structure sets outside (`crates/engine/src/testkit`, `*.test.ts(x)`, `*.test-helpers.ts`, `test-setup.ts`, `src/testing/overlap-data`) is never a product line.
- *Thin end-to-end path.* One turn on a recorded Codex transcript through `MOD-02` (`Engine` start, thread start, turn to completion), its events through the Tauri adapter `MOD-04` headless, and the interface state of `MOD-05` reduced from those engine-produced events.
- *Armed.* An open pull request with auto-merge enabled.

**Boundary.**

- **CLM-001** — The boundary check and router themselves are `DEL-01-01`'s; this deliverable runs them. Showing that the gate fails on each known attack is `DEL-01-03`'s.
- `nightly.yml` keeps running the full suite (`cargo test --workspace --locked`, and in `packages/ui` `npm ci`, `npm run typecheck`, `npm test`, `npm run consumer`) without live supplier binaries. Live pinned Codex, Antigravity and Claude Code qualification stays on release and supplier-pin updates (SOW-008).
- The required job keeps the name `harness`. This deliverable changes what `harness` runs inside that job and makes no change to GitHub repository settings, branch protection, rulesets, required check names or auto-merge enablement, and gives no agent standing authority to merge or arm a pull request; those stay with the owner. It corrects `AGENTS.md`'s account of what `harness` runs in the same pull request.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Every step of `harness` that can fail the job carries a purpose warrant, and each warrant names an item that exists.
- **REQ-002** — `harness` chooses one route per pull request as the Ontology defines and runs exactly that route's gate steps.
- **REQ-003** — The Rust and interface tests a pull request runs are derived from the Cargo and npm build graph of the files it changes; a change to a crate or package runs the fast tests of everything that depends on it, and an interface-route change runs no Rust test.
- **REQ-004** — A changed product line that no test executes fails the job, naming the file and line. Rust coverage is measured with `cargo-llvm-cov` and interface coverage with `@vitest/coverage-v8`; generated type declarations are held by bindings zero-drift and `npm run typecheck` instead.
- **REQ-005** — A mutant of a changed product line that every test survives fails, naming the mutant. Rust mutation testing uses `cargo-mutants` scoped to the diff. It runs in `harness` while the job stays fast; where its measured time would take a typical code pull request past 5 minutes, it runs on `main` after merge instead, a surviving mutant there opens the same failure route as any `main` failure, and the same command runs locally before a pull request is opened.
- **REQ-006** — The thin-path runner drives the thin end-to-end path and writes a compact result naming the commit and each stage's pass or failure; a broken stage fails the job.
- **REQ-007** — When `checks.yml` or `nightly.yml` fails on `main`, every armed pull request has auto-merge disabled, without waiting for an agent.
- **REQ-008** — The `harness` job is fast on a typical code pull request.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: building the boundary check and router (`DEL-01-01`), and proving the gate against attack (`DEL-01-03`), are each cited to its owner in CLM-001.
- **REQ-010** — The source-comment check runs over the whole tracked tree on every route, so a hygiene breach fails the job wherever it lands.

### Acceptance criteria

- **AC-001** — Each failing step of `harness` shows a purpose warrant, and every warrant resolves to an existing criterion, `MustHold`, boundary rule or defect check.
- **AC-002** — A doc-route pull request (including one under `execution/PKG-*/`) runs the safety scan, boundary check and router report and nothing that needs a build; a structure-route pull request runs those steps and no Rust or interface build of this deliverable's; an engine-route pull request runs every gate step.
- **AC-003** — An interface-route pull request runs no Rust step (no `cargo clippy`, Rust test, Rust coverage, Rust mutation or `npm run bindings`) and runs the interface typecheck, tests, changed-line coverage, consumer check and the thin path's `MOD-05` stage; one changing `crates/engine` runs the fast tests of `MOD-02` to `MOD-05` and bindings zero-drift.
- **AC-004** — A pull request adding an executable product line that no test executes fails, naming that line; a change only to generated type declarations is not reported by coverage.
- **AC-005** — Product code whose tests survive a mutant fails, naming the mutant: in `harness` when mutation runs there, or on `main` after merge and in the local run of the same command when it runs there. The delivering pull request reports the measured time that chose the route.
- **AC-006** — Breaking any stage of the thin end-to-end path fails the job, and a passing run leaves a result that names the commit.
- **AC-007** — A failure of `checks.yml` or `nightly.yml` on `main` leaves no armed pull request.
- **AC-008** — Bindings that differ from a fresh `npm run bindings` fail the job.
- **AC-009** — The `harness` job of the delivering pull request and of a typical code pull request finishes in at most 5 minutes of wall time, measured on the hosted runner.
- **AC-010** — The delivering pull request adds no gate-attack regression case and changes neither the boundary check nor the router beyond calling them.
- **AC-011** — A tracked source file whose comments carry a deferral or workaround marker, a suppression without its reason, commented-out code or a workflow or session reference fails the safety scan, naming the file, line and rule; `SAFETY:` annotations, doc comments, brief local why-invariants and `Warrant:` lines under `.github/` pass.

## Production and Verification Method — Praxeology

**Method choices.**

- Coverage and mutation are scoped to the diff, so their cost follows the size of the change, not of the product.
- The disarm workflow runs on GitHub's `workflow_run` completion of `checks` and `nightly` on `main`, with only the permission it needs to disable auto-merge.
- New test-only dependencies (`proptest`, coverage and mutation tools) are added as dev-dependencies or CI-installed tools and pinned; none reaches a shipped artifact.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes each step of `checks.yml` for a purpose warrant and resolves each warrant against the scopes, `execution/PRODUCT_STRUCTURE.md` and the named defect checks.
- **VER-002** — AC-002 and AC-003, executable check: observes the steps and tests that run on pull requests built to touch only docs, only `execution/PKG-*/`, only `execution/PRODUCT_STRUCTURE.md`, only `packages/ui` ordinary code and only `crates/engine`.
- **VER-003** — AC-004, AC-005 and AC-008, executable check: observes the failure and reason on changes built with an uncovered executable line, a changed generated type only, a surviving mutant and drifted bindings; the mutant case is observed on whichever route REQ-005 selected, in `harness` or on `main` of a scratch fork and in the local command.
- **VER-004** — AC-006, executable check: observes the runner's result on the head commit and its failure with each stage broken in turn.
- **VER-005** — AC-007, executable check: observes the armed state of a test pull request after a failure is forced on `main` of a scratch fork.
- **VER-006** — AC-009, executable check: observes the hosted runner's job durations.
- **VER-007** — AC-010, judgment by the independent reviewer of the delivering pull request: reads its diff against CLM-001.
- **VER-008** — AC-011, executable check: observes the safety scan's verdict and reason on scratch changes adding each forbidden comment and each allowed one (`DEL-01-03`'s comment case).

## Governing Values and Decisions — Axiology

- **AX-001** — *Every check earns its place.* Better is fewer required steps that cannot name what they hold; the target is none. This is never bought by removing a step that holds a criterion, `MustHold` or boundary rule.
- **AX-002** — *Fast enough to run on every change.* Better is a shorter `harness` job. This is never bought by moving a check that holds a `MustHold` off the pull request without a `main` run that fails the same way.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-003 OBJ-002 | REQ-001 | AC-001 | VER-001 | Every failing step's warrant resolves to an item that exists |
| OUT-001 | SOW-003 OBJ-001 | REQ-002 REQ-003 | AC-002 AC-003 | VER-002 | The steps and tests run on each route |
| OUT-002 | SOW-004 OBJ-002 | REQ-004 REQ-005 | AC-004 AC-005 | VER-003 | The uncovered line and the surviving mutant are named, on the route REQ-005 selected |
| OUT-001 | SOW-003 OBJ-001 | REQ-002 | AC-008 | VER-003 | Drifted bindings fail the job (`IF-03`) |
| OUT-003 | SOW-005 OBJ-002 | REQ-006 | AC-006 | VER-004 | Each broken stage fails; a pass names the commit |
| OUT-004 | SOW-006 OBJ-002 | REQ-007 | AC-007 | VER-005 | No pull request is left armed after a forced `main` failure |
| OUT-001 | SOW-003 OBJ-002 | REQ-008 | AC-009 | VER-006 | Hosted runner job durations of at most 5 minutes |
| OUT-001 | SOW-003 OBJ-002 | REQ-009 CLM-001 | AC-010 | VER-007 | The delivering diff, read against CLM-001 |
| OUT-001 | SOW-003 OBJ-002 | REQ-010 | AC-011 | VER-008 | Each forbidden comment fails the safety scan by its rule; allowed comments pass |
