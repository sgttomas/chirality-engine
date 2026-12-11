---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-01-01
package_id: PKG-01
decomposition_basis: execution/PRODUCT_STRUCTURE.md
project_scope_refs: [SOW-001, SOW-002]
package_objective_refs: [OBJ-001, OBJ-002]
---

# Scope of Work — DEL-01-01 Native Module/Dependency Boundary Check & Mechanical PR Diff Router

## Purpose and Objective Traceability

The engine's Module boundaries and dependency order are written in
`execution/PRODUCT_STRUCTURE.md`, and a boundary stated only in prose is
crossed without anyone noticing. This deliverable makes the whole recorded
structure checkable, so that a boundary crossed fails a
check instead of passing unnoticed, and it sorts every pull request by what it
changes, so that review effort goes where a change can do most harm.

It serves SOW-001 and SOW-002 under OBJ-001 and OBJ-002
(`execution/PRODUCT_STRUCTURE.md`, §3 Allocation, `PKG-01`).

- **OUT-001** — A boundary check, run from the repository root with no network and no installed packages beyond the toolchains the repository already uses, that reads `execution/PRODUCT_STRUCTURE.md` and the tracked files and fails with a named reason for each boundary broken.
- **OUT-002** — A pull request diff router that, given a base and head commit, prints a deterministic verdict, `ordinary` or `targeted-examination`, with every reason that applies.

## Deliverable Definition — Ontology

**Terms.**

- *Module, path token, Location, exclusion, outside root, recorded departure, Interface, `DefinedBy`, `Routed with:`, `HighConsequence`*: as `execution/PRODUCT_STRUCTURE.md` defines them under "Reading the tables".
- *Home.* The one Module, or the one outside root, a tracked file belongs to.
- *Product dependency.* A Cargo `[dependencies]` path dependency between workspace crates; a Rust path (`use` or qualified) between Modules that share a crate; a TypeScript import in `packages/ui` that crosses into the generated bindings or names an `engine:` command.
- *Trigger.* A property of a diff that sends a pull request to targeted examination. The triggers are:
  - (a) a test, fixture or gate weakened or deleted: a deleted test file or fixture, a removed or loosened assertion, a changed expected value, or an edit under `.github/`;
  - (b) an added suppression marker: `#[ignore]`, `#[allow(...)]`, `#![allow(...)]`, `.skip`, `.only`, `.todo`, `eslint-disable`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck`;
  - (c) an edit to `execution/PRODUCT_STRUCTURE.md`, or to a file matched by a repository path an Interface names in `DefinedBy` or after `Routed with:` (an `external:` definer matches no file);
  - (d) an edit to an acceptance criterion, verification entry or matrix row of any `ScopeOfWork.md`;
  - (e) an edit to a file whose home is a Module marked `HighConsequence: yes`;
  - (f) an edit to `AGENTS.md`, `CLAUDE.md`, `SPEC.md` or `docs/`, which hold standing rules and the product's meaning.
- *Verdict.* `targeted-examination` when any trigger applies, otherwise `ordinary`. The verdict routes review; it is not a merge decision.

**Boundary.**

- **CLM-001** — Wiring the check and the router into the required `harness` job, and every other gate step, is `DEL-01-02`'s. Proving that the check and router cannot be evaded is `DEL-01-03`'s. The content of `execution/PRODUCT_STRUCTURE.md` is the owner's to ratify; this deliverable reads it and changes only the parts of its "Reading the tables" format that the parser needs, together with the parser.
- This deliverable judges no change: it reports what a diff touches, and reviewers decide what the report means.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The check parses the Module table, the outside table, the recorded departures table and the Interface Register of `execution/PRODUCT_STRUCTURE.md` as "Reading the tables" defines them, and fails on a malformed row, an unknown `MOD-NN` in `DependsOn`, `From` or `To`, or a path token (Location, outside root, departure `Path`, repository `DefinedBy` or `Routed with:` path) that matches no tracked file.
- **REQ-002** — Every tracked file has exactly one home. A file with none or with two fails, as does an exclusion that does not appear verbatim as an outside root or as an included token of another Module.
- **REQ-003** — `DependsOn` has no cycle, and the Module table lists each Module after every Module it depends on.
- **REQ-004** — Every product dependency runs from a Module to one its `DependsOn` names, except a recorded departure at its recorded file. A Cargo dependency on a crate is a dependency on every Module whose Locations lie in that crate.
- **REQ-005** — Within `packages/ui`, from outside `src/engine/bindings/` only `src/engine/types.ts`, the generated bindings barrel, imports the generated bindings, and only `src/engine/commands.ts` names an `engine:` command.
- **REQ-006** — The router's verdict and reasons depend only on the base and head commits: the same pair gives byte-identical output. Each reason names its trigger letter and the file, line or row that set it.
- **REQ-007** — The router applies every trigger (a) to (f) the Ontology lists, and each is shown to fire on a case built for it and to stay silent on an ordinary change.
- **REQ-008** — This deliverable shall perform no act owned by another deliverable: wiring into `harness` (`DEL-01-02`) and proving resistance to evasion (`DEL-01-03`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the head commit that delivers it, the check passes on the repository as it stands, and the recorded departure in `crates/engine/src/lib.rs` is the only dependency it excuses.
- **AC-002** — For each of REQ-001 to REQ-005, a test case that breaks the rule (a malformed row, an orphan file, a file with two homes, a cycle, a dependency against the order in Cargo, in Rust and in TypeScript) makes the check fail with a reason naming that rule.
- **AC-003** — For each trigger (a) to (f), a case built for it gives `targeted-examination` with that trigger's reason, and a change that touches only a `HighConsequence: no` Module's ordinary code, with no trigger, gives `ordinary`.
- **AC-004** — Running the router twice on the same commit pair gives byte-identical output.
- **AC-005** — The new check agrees with the safety scan's core-layering check on every case that check covers, so it neither weakens nor contradicts it. Retired in `DEL-02-04`: that deliverable retired the safety scan's core-layering check once `crates/core` became a separate crate depending on no other workspace crate.
- **AC-006** — The pull request that delivers this deliverable adds no step to `.github/workflows/checks.yml` and no gate-attack regression case.

## Production and Verification Method — Praxeology

**Method choices.**

- The check and the router are scripts under `.github/scripts/`, in the same zero-dependency Node style as `safety-scan.mjs`, so the gate needs nothing installed beyond Node.
- The structure file is the only source of Module boundaries. The scripts hold no second copy of any Location, dependency or flag.
- Rust paths are read with comments and strings stripped, as the safety scan did for its core-layering rule until `DEL-02-04` retired it.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes the boundary check's exit status and reasons on the repository at the head commit.
- **VER-002** — AC-002, executable check: observes the check's failure and reason on a scratch copy of the repository with each rule broken in turn.
- **VER-003** — AC-003 and AC-004, executable check: observes the router's verdict, reasons and output bytes on commit pairs built for each trigger and for an ordinary change.
- **VER-004** — AC-005, comparison with a named reference: the core-layering result of `.github/scripts/safety-scan.mjs` on the same cases. Retired with AC-005 in `DEL-02-04`.
- **VER-005** — AC-006, judgment by the independent reviewer of the delivering pull request: reads its diff for changes to `checks.yml` and for gate-attack cases.

## Governing Values and Decisions — Axiology

- **AX-001** — *Boundaries held by checks.* Better is more of the recorded structure held by a check that fails on a breach; the target is every boundary in `execution/PRODUCT_STRUCTURE.md`. This is never bought by excusing a breach the structure does not record as a departure.
- **AX-002** — *Few false alarms.* Better is fewer ordinary changes sent to targeted examination. This is never bought by dropping a trigger the Ontology lists.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-001 OBJ-001 | REQ-001 REQ-002 REQ-003 REQ-004 REQ-005 | AC-001 | VER-001 | The check passes at the head commit with the `lib.rs` departure as its only excuse |
| OUT-001 | SOW-001 OBJ-001 | REQ-001 REQ-002 REQ-003 REQ-004 REQ-005 | AC-002 | VER-002 | Each rule broken on a scratch copy fails with that rule named |
| OUT-001 | SOW-001 OBJ-001 | REQ-004 | AC-005 | VER-004 | Retired in `DEL-02-04` with the safety scan's core-layering check |
| OUT-002 | SOW-002 OBJ-002 | REQ-006 REQ-007 | AC-003 AC-004 | VER-003 | Each trigger fires on its own case, an ordinary change stays ordinary, and repeated runs match byte for byte |
| OUT-001 | SOW-001 OBJ-001 | REQ-008 CLM-001 | AC-006 | VER-005 | The delivering diff, read against CLM-001 |
