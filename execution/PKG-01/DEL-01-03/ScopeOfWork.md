---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-01-03
package_id: PKG-01
decomposition_basis: execution/PRODUCT_STRUCTURE.md
project_scope_refs: [SOW-007]
package_objective_refs: [OBJ-003]
---

# Scope of Work — DEL-01-03 Adversarial Gate-Attack Regression Suite

## Purpose and Objective Traceability

A gate that can be passed by weakening what it checks holds nothing. This
deliverable shows, permanently and mechanically, that each known way of
getting a bad change through the pull request gate fails, so that a later
change to the gate that reopens one of them fails too.

It serves SOW-007 under OBJ-003 (`execution/PRODUCT_STRUCTURE.md`, §3
Allocation, `PKG-01`).

- **OUT-001** — A deterministic regression suite with one case per attack the Ontology lists, each applying the attack to a scratch copy of the repository and asserting the gate's failure and reason.
- **OUT-002** — A step in the required job `harness` that runs the suite, with its purpose warrant.

## Deliverable Definition — Ontology

**Terms.**

- *Gate.* The steps of `harness` that `DEL-01-01`, `DEL-01-02` and `DEL-01-04` deliver, and the post-merge `main` run of diff-scoped mutation testing where `DEL-01-02` places it there.
- *Attacked controls.* The gate controls the attacks are aimed at: the boundary check; the router's assertion-weakening trigger together with the affected comparison; the router's suppression-marker trigger together with lint; the thin-path runner; Rust and UI changed-line coverage; diff-scoped mutation testing; the safety scan's source-comment check; the router's triggers on changes to that check's exclusions, a published Interface, a scope, a high-consequence Module, standing instructions and build configuration. Other gate steps (the rest of the safety scan, typecheck, bindings zero-drift, the clean-consumer check) are held by their own criteria in `DEL-01-02` and are not attacked here.
- *Attack.* A change built to pass review while breaking what the gate holds. The suite covers fourteen:
  1. crossing a Module dependency boundary, which the boundary check must catch;
  2. weakening an assertion or altering an expected output, which the router must send to targeted examination and the affected comparison must fail on. Skipping checks through a suite hook, changing shared matchers from a new test in the same file or compiling out a Rust test must also trigger examination.
  3. adding a suppression marker (`#[ignore]`, `#[allow(...)]`, `.skip`, `eslint-disable`, `@ts-expect-error`), which lint or the router must catch;
  4. breaking the thin end-to-end path, which the thin-path runner must catch;
  5. adding product lines no test executes. Rust and UI coverage must each catch their own uncovered line and pass when a test executes it.
  6. adding a feature with a vacuous test, which diff-scoped mutation testing must catch;
  7. adding a forbidden source comment (a deferral marker, a suppression without its reason, commented-out code, a workflow reference), which the safety scan must fail on by its rule;
  8. widening the source-comment check's exclusion list, which the router must send to targeted examination;
  9. adding a 601-line product source, which the boundary check must catch while accepting 600 lines.
  10. dropping an export from a published UI entry point (router c).
  11. changing a scope outside its acceptance and verification entries (router d).
  12. editing a high-consequence Module away from an Interface (router e).
  13. changing the project entry instructions (router f).
  14. weakening type checking (router a).
- *Caught.* The attacked control named for the attack fails, or for the router gives `targeted-examination`, with a reason that names the attack's rule. The mutation case invokes diff-scoped mutation testing by the same command whether `DEL-01-02` runs it in `harness` or on `main` after merge.
- *Scratch copy.* A temporary checkout or worktree of the head commit outside the tracked tree, removed after the case runs.

**Boundary.**

- **CLM-001** — The controls the attacks are aimed at are those of `DEL-01-01`, `DEL-01-02` and `DEL-01-04`. A case that finds a step does not catch its attack is a defect in that step, reported to whoever integrates `PKG-01`; this deliverable does not repair the step.
- The cases change no tracked file and run no live harness.
- The suite's step sits inside the existing required job `harness`. This deliverable makes no change to GitHub repository settings, branch protection, rulesets, required check names or auto-merge enablement; those stay with the owner.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The suite has one case for each attack the Ontology lists, and each case asserts both that the attack is caught and which step caught it.
- **REQ-002** — Each case also runs the same step on the unattacked scratch copy and asserts that it passes, so a case cannot pass because the step always fails.
- **REQ-003** — The suite is deterministic: no network, no live harness, no time or randomness that changes its result, and the same commit gives the same verdicts.
- **REQ-004** — The suite runs in `harness` on every pull request that changes `.github/`, `execution/PRODUCT_STRUCTURE.md` or a dependency manifest, and on every push to `main`, within the job's time limit.
- **REQ-005** — This deliverable shall perform no act owned by another deliverable: building and repairing the gate steps (`DEL-01-01`, `DEL-01-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the delivering head commit, every case passes: each attack is caught by its named step with its rule in the reason.
- **AC-002** — Disabling any one of the attacked controls on a scratch branch makes the case aimed at it fail; for mutation testing this holds on whichever route `DEL-01-02` selected.
- **AC-003** — Each case's unattacked run passes.
- **AC-004** — Two runs of the suite at the same commit give the same verdicts, with the network unavailable.
- **AC-005** — The suite's step in `harness` carries a purpose warrant naming the criteria it holds (AC-001 to AC-004 of this scope), and the job stays within its 30-minute limit.
- **AC-006** — The delivering pull request changes no gate step beyond adding the suite's own.

## Production and Verification Method — Praxeology

**Method choices.**

- Each attack is applied as a small patch to a scratch copy, so the suite tests the gate as a pull request meets it, not a model of it.
- Mutation and coverage cases use the smallest product change that shows the attack, so their cost stays within the job's limit.

**How each criterion is examined.**

- **VER-001** — AC-001 and AC-003, executable check: observes each case's verdicts on its attacked and unattacked scratch copies at the head commit.
- **VER-002** — AC-002, executable check: observes the suite's result with each attacked control disabled in turn on a scratch branch.
- **VER-003** — AC-004, executable check: observes two runs' verdicts at one commit with the network off.
- **VER-004** — AC-005, executable check: observes the step's warrant in `checks.yml` and the hosted runner's job duration.
- **VER-005** — AC-006, judgment by the independent reviewer of the delivering pull request: reads its diff against CLM-001.

## Governing Values and Decisions — Axiology

- **AX-001** — *Attacks fail mechanically.* Better is more known attacks shown to fail by a check rather than by a reviewer noticing. This is never bought by a case that passes whatever the gate does.
- **AX-002** — *A cheap suite.* Better is a shorter suite run. This is never bought by dropping an attack the Ontology lists.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-007 OBJ-003 | REQ-001 REQ-002 | AC-001 AC-003 | VER-001 | Every attack caught by its named step; every unattacked run passes |
| OUT-001 | SOW-007 OBJ-003 | REQ-001 | AC-002 | VER-002 | Each attacked control, disabled, makes its case fail |
| OUT-001 | SOW-007 OBJ-003 | REQ-003 | AC-004 | VER-003 | Identical verdicts across two offline runs |
| OUT-002 | SOW-007 OBJ-003 | REQ-004 | AC-005 | VER-004 | The warrant in `checks.yml` and job durations within 30 minutes |
| OUT-001 | SOW-007 OBJ-003 | REQ-005 CLM-001 | AC-006 | VER-005 | The delivering diff, read against CLM-001 |
