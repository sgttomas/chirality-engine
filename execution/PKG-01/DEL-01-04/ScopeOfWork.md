---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-01-04
package_id: PKG-01
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-046, SOW-048, SOW-149]
package_objective_refs: [OBJ-010]
---

# Scope of Work — DEL-01-04 Native Boundary and Module-Size Checks

## Purpose and Objective Traceability

Once every engine Module is its own crate, Cargo's dependency graph holds the
Module order, and the JavaScript parsers that police Module ownership and
layering from source text become a second, weaker copy of what the compiler
already enforces. This deliverable replaces them with a check read from the
build tools' own data, adds the file-size limit as a check, and deletes the
parsers, so the gate holds the same boundaries with less code of its own.

It serves SOW-046 and SOW-048 under OBJ-010
(`execution/_Decomposition/DECOMPOSITION.md`, §8 and §14, `PKG-01`). It lands
in no Module.

- **OUT-001** — A native boundary check that reads `cargo metadata` and the interface package's manifest with the Module table of `execution/PRODUCT_STRUCTURE.md`, and fails with a named reason when a dependency runs against the Module order.
- **OUT-002** — A size check that fails, naming the file and its line count, when a product source file exceeds the limit.
- **OUT-003** — File homes and `changed-lines.mjs`'s product-line classification taken from the native data instead of the parsed Locations and the Rust module parser.
- **OUT-004** — The removal of the replaced parsers, with gate-attack cases for both new checks and a warrant on each new step in `checks.yml`.

## Deliverable Definition — Ontology

**Terms.**

- *Module, outside root, `DependsOn`, Interface*: as `execution/PRODUCT_STRUCTURE.md` defines them under "Reading the tables".
- *Native data.* `cargo metadata` for the workspace (its members, their manifest paths and their dependencies), and `packages/ui/package.json` with the files the package packs.
- *Crate dependency.* A non-dev dependency (`[dependencies]` or `[build-dependencies]`) of one workspace crate on another. A dev-dependency is test code and is not a Module dependency.
- *Product source file.* A tracked `.rs`, `.ts` or `.tsx` file whose home is a Module. Unit tests beside their code (`*_tests.rs`, `tests.rs`) are included; files under an outside root are not.
- *Limit.* 600 lines — the concrete mechanical threshold fixed by this scope to enforce the "about 600 lines" figure of `docs/PRD.md` §7 and `AGENTS.md`. A file over 600 lines is split; there is no list of exempt files.
- *Replaced parsers.* `.github/scripts/rust-modules.mjs`; the Locations parsing in `product-structure.mjs` and `boundary-check.mjs`; the core-layering part of `safety-scan.mjs`, which `DEL-02-04` has already retired with `MOD-03` on the owner's decision (DEL-02-04/TBD-002); and any script those removals leave with no caller.
- *One job.* SOW-046's other half: each module does one job. It is a judgment, not a count.

**Boundary.**

- **CLM-001** — Carving the Modules into crates is the carving deliverables' work: `DEL-03-03` (`crates/anchor`), `DEL-02-01` (`crates/core`, `crates/adapters`), `DEL-03-02` (`crates/install`) and `DEL-05-01` (`crates/mcp`). Removing `MOD-03`, the last boundary inside a crate, is `DEL-02-04`'s; this deliverable runs after it. Removing `crates/embedded` is `DEL-06-01`'s. Keeping each product file under the limit, and each module to one job, belongs to the Package that changes that file and to that change's independent review; this deliverable checks the size and changes no product code.
- GitHub repository settings, branch protection, rulesets and required check names stay with the owner. The required job keeps the name `harness`.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The native boundary check takes each Module's crate or package from the native data and the Module table, and fails, naming both Modules and the crates, on any crate dependency from a Module to one its `DependsOn` does not name. It excuses no dependency against the order: every recorded departure ends before this deliverable lands.
- **REQ-002** — The gate-attack suite's Module-boundary attack is rebuilt as a crate dependency against the order, is caught by the native check, and still fails when that check is disabled.
- **REQ-003** — The size check fails on every product source file over the limit and names each one with its line count. It reads the Module homes from the same native data as REQ-001.
- **REQ-004** — Every script that resolves a file's home (the boundary check, the router's high-consequence trigger and `changed-lines.mjs`) takes it from the native data and the outside roots, and gives every tracked file the same home as before.
- **REQ-005** — `changed-lines.mjs` selects the same changed product lines as before, including its exclusion of test code beside product code, and is moved onto the native data before `rust-modules.mjs` is deleted.
- **REQ-006** — The replaced parsers are deleted, and no remaining script or workflow step uses them. Checks not named as replaced, such as the TypeScript import rules and the safety scan's other parts, stay.
- **REQ-007** — Each new or changed step in `checks.yml` carries a warrant naming the criterion of this scope it holds.
- **REQ-008** — In the same pull request, the delivering change amends or retires each earlier criterion it supersedes: DEL-01-01/REQ-001, DEL-01-01/REQ-002, DEL-01-01/REQ-004 and DEL-01-01/AC-005 where they rest on parsed Locations, Rust paths or the core-layering scan, and corrects `AGENTS.md`'s account of the safety scan and the "Reading the tables" text of `execution/PRODUCT_STRUCTURE.md` to what the checks now hold.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: carving Modules into crates (`DEL-03-03`, `DEL-02-01`, `DEL-03-02`, `DEL-05-01`), removing `MOD-03` (`DEL-02-04`) and removing `crates/embedded` (`DEL-06-01`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the delivering head commit, the native boundary check and the size check pass on the repository as it stands.
- **AC-002** — A gate-attack case adding a crate dependency against the Module order makes the native boundary check fail with both Modules named; its unattacked run passes; with the check disabled the case fails.
- **AC-003** — A gate-attack case adding a product source file of 601 lines makes the size check fail with that file and count named; a file of 600 lines passes; with the check disabled the case fails.
- **AC-004** — On the base and head pairs the delivering pull request lists, which together touch every Module, unit tests beside code, `#[cfg(test)]` items and the generated bindings, `changed-lines.mjs` selects the same product lines after the change as before it.
- **AC-005** — Every tracked file at the delivering head has the same home from the native data as the replaced boundary check gives it.
- **AC-006** — No replaced parser remains in the tree, no script imports one, and no step of `checks.yml` runs one.
- **AC-007** — `warrant-check.mjs` passes, and each new or changed step's warrant names a criterion of this scope.
- **AC-008** — The superseded earlier criteria are amended or retired in the delivering change, no warrant names a retired criterion, and `AGENTS.md` and `execution/PRODUCT_STRUCTURE.md` describe the checks as they now are.
- **AC-009** — The delivering diff changes no product code, carves no Module and changes no repository setting.

## Production and Verification Method — Praxeology

**Method choices.**

- The checks are zero-dependency Node scripts under `.github/scripts/`, like the rest of the gate, reading `cargo metadata --locked` and `npm pack --dry-run --json` output rather than source text.
- The Module table stays the only record of the Module order; the native data gives membership, never a second copy of the order.
- The new checks land and pass beside the old parsers first; the parsers are deleted in the same pull request only after the comparisons of AC-004 and AC-005 agree.

**How each criterion is examined.**

- **VER-001** — Executable check (observes both checks' exit status and reasons at the delivering head): an implementation that misreads dev-dependencies, generated files or outside roots as product fails on the present tree.
- **VER-002** — Executable check (observes the gate-attack case's attacked, unattacked and control-disabled runs): an implementation that skips a crate or reads only some dependency kinds lets the attacked tree pass.
- **VER-003** — Executable check (observes the size case at 601 and 600 lines and with the check disabled): an off-by-one limit, or a check that misses a Module's files, gives the wrong verdict on one of the runs.
- **VER-004** — Comparison with a named reference (the output of `changed-lines.mjs` at the parent commit on the same base and head pairs): an implementation that loses the `#[cfg(test)]` or test-file exclusion selects different lines.
- **VER-005** — Comparison with a named reference (the homes the replaced boundary check assigns at the parent commit): a file left homeless, given two homes or moved to another Module differs.
- **VER-006** — Executable check (observes the tree, the scripts' imports and the steps of `checks.yml` at the delivering head): a parser left behind or still called is found.
- **VER-007** — Executable check (runs `warrant-check.mjs` at the delivering head): a step with no warrant, or a warrant naming nothing that exists, fails.
- **VER-008** — Judgment by the independent reviewer of the delivering pull request: reads the earlier scopes' criteria, the warrants, `AGENTS.md` and `execution/PRODUCT_STRUCTURE.md` against the checks as they now run; a criterion or description still naming a removed check fails.
- **VER-009** — Judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001; a product-code edit, a Module carve or a settings change fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Boundaries held by the build.* Better is more of the Module order held by Cargo's own graph and less by scripts that read source text; the target is no source parser for Module ownership or layering. This is never bought by a boundary losing its check while the boundary still exists.
- **AX-002** — *Less gate code.* Better is fewer lines under `.github/scripts/` for the same holdings; this deliverable is justified by the parsers it deletes. This is never bought by a weaker comparison of homes or product lines than AC-004 and AC-005 require.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-048 OBJ-010 | REQ-001 | AC-001 | VER-001 | Both checks pass at the delivering head |
| OUT-001 | SOW-048 OBJ-010 | REQ-001 REQ-002 | AC-002 | VER-002 | The crate-order attack is caught, its clean run passes, and the disabled check lets it through |
| OUT-002 | SOW-046 OBJ-010 | REQ-003 | AC-003 | VER-003 | 601 lines fails with the file named; 600 passes |
| OUT-003 | SOW-048 OBJ-010 | REQ-005 | AC-004 | VER-004 | Identical product-line selections before and after on the listed pairs |
| OUT-003 | SOW-048 OBJ-010 | REQ-004 | AC-005 | VER-005 | Identical homes for every tracked file |
| OUT-004 | SOW-048 OBJ-010 | REQ-006 | AC-006 | VER-006 | No replaced parser in the tree or the gate |
| OUT-004 | SOW-046 SOW-048 OBJ-010 | REQ-007 | AC-007 | VER-007 | `warrant-check.mjs` passes with this scope's criteria named |
| OUT-004 | SOW-048 OBJ-010 | REQ-008 | AC-008 | VER-008 | Earlier criteria, warrants and descriptions match the checks that run |
| OUT-004 | SOW-046 SOW-048 OBJ-010 | REQ-009 CLM-001 | AC-009 | VER-009 | The delivering diff, read against CLM-001 |
