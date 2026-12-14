---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-03-01
package_id: PKG-03
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-020, SOW-079]
package_objective_refs: [OBJ-005]
---

# Scope of Work — DEL-03-01 Minimum and Tested Versions

## Purpose and Objective Traceability

Harnesses are equal, so none can be the special one the engine is pinned to.
This deliverable gives each managed harness the same two version facts, the
oldest release it accepts and the release its tests are taken at, refuses a
release below the first, reports both, and removes the idea of a Codex pin
from the install logic, the API and the documents that set review rules.

It serves SOW-020 under OBJ-005 (`execution/_Decomposition/DECOMPOSITION.md`,
§8 and §14, `PKG-03`). It lands in `MOD-08`, with version fields in `IF-03`
(`MOD-02`) and their generated bindings in `MOD-05`.

- **OUT-001** — One version record per harness in `MOD-08`, giving its Minimum Version and its Tested Version.
- **OUT-002** — Refusal of any release below a harness's Minimum Version, on every harness.
- **OUT-003** — Each harness's Minimum Version and Tested Version as typed fields in `IF-03` and its generated bindings.
- **OUT-004** — Documents that present no harness as pinned: `docs/PRD.md`, `AGENTS.md`, and the reference-versions section of `docs/harnesses.md`.

## Deliverable Definition — Ontology

**Terms.**

- *Minimum Version, Tested Version, Pin*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *Version record.* The Minimum Version and Tested Version of one harness, held in `MOD-08`'s code. It is not written into the shared folder.
- *Below the minimum.* A release version whose three numbers compare lower than the Minimum Version's.
- *Incompatible.* The install state of a harness whose resolved version is below its minimum: it is reported with both versions and never started.
- *Pin wording.* Text that presents one harness's version as the engine's special fixed revision. An application's pin of an engine revision, and the pinned Chirality Library revision, are not pin wording.

**Boundary.**

- **CLM-001** — Moving managed installs into `crates/install` is `DEL-03-02`'s, and this deliverable follows it. Moving Codex's Tested Version to `0.174.0`, its recorded data and its protocol types, and setting Codex's Minimum Version with them, is `DEL-04-01`'s. Recording Claude Code and Antigravity data at their Tested Versions is `DEL-04-02`'s. Showing the versions in the interface's harnesses view is `DEL-07-02`'s.
- The Minimum Versions of Claude Code and Antigravity are chosen by the owner.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Each of Codex, Claude Code and Antigravity has exactly one version record, and the install logic reads every harness's minimum from it the same way; no code path treats Codex's minimum as special.
- **REQ-002** — An install, update or roll back to a release below the harness's Minimum Version fails with a typed error and leaves the working version, on every harness.
- **REQ-003** — A harness whose resolved version is below its minimum, including one another application made active in the shared folder, is Incompatible and is never started, on every harness.
- **REQ-004** — `IF-03` carries each harness's Minimum Version and Tested Version as typed fields, and the generated bindings equal a fresh `npm run bindings`.
- **REQ-005** — Each Tested Version equals the version of that harness the Interface Register names for its wire (`IF-09`, `IF-11`, `IF-12`).
- **REQ-006** — The version records leave the frozen shared-folder layout (`IF-04`) unchanged.
- **REQ-007** — No tracked document or code presents a harness as pinned. In `AGENTS.md` the high-consequence item that names the Codex supplier pin names every harness's Minimum and Tested Version alike, and PRD/REQ-020 refers to the Tested Version.
- **REQ-008** — The Minimum Versions of Claude Code and Antigravity are recorded as the owner chooses them; until chosen, they stay open in this scope.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: moving installs into their crate (`DEL-03-02`), moving Codex's Tested Version and data (`DEL-04-01`), recording the other harnesses' data (`DEL-04-02`) and showing versions in the interface (`DEL-07-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — For each of the three harnesses, a release below its minimum is refused on install, update and roll back with a typed error, and the active version is unchanged.
- **AC-002** — For each of the three harnesses, a shared folder whose active version is below the minimum gives Incompatible with both versions, and no process of that harness is started.
- **AC-003** — The snapshot reports a Minimum Version and a Tested Version for every harness, and the bindings equal a fresh generation.
- **AC-004** — Each Tested Version equals the version the Interface Register's `DefinedBy` names for that harness.
- **AC-005** — A shared folder written by `v0.4.0` reads unchanged, and no new file appears in it.
- **AC-006** — Every match of "pin" in tracked documents and code is either removed or an engine-revision or Library pin, and the high-consequence item in `AGENTS.md` names all three harnesses alike.
- **AC-007** — The delivering diff makes none of the moves CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The version records are compiled constants in `MOD-08`, one table keyed by harness. No new configuration or file is introduced.
- The existing comparison of release versions is reused for every harness.

**How each criterion is examined.**

- **VER-001** — Executable check (observes install, update and roll back of a loopback-served release below the minimum, per harness): an implementation that checks only Codex lets a Claude Code or Antigravity release through.
- **VER-002** — Executable check (observes the install state and process launches with a below-minimum active version written into a scratch shared folder, per harness): an implementation that starts it, or reports it Ready, fails.
- **VER-003** — Executable check (observes the snapshot's version fields for all three harnesses and the bindings zero-drift step): a missing harness, an untyped field or drifted bindings fail.
- **VER-004** — Comparison with a named reference (the `DefinedBy` versions of `IF-09`, `IF-11` and `IF-12` in `execution/PRODUCT_STRUCTURE.md`): a stale or mistyped Tested Version differs.
- **VER-005** — Comparison with a named reference (the shared-folder layout in `docs/harnesses.md` §The shared folder, and a folder written by `v0.4.0`): an implementation that writes a version record into the folder, or misreads the old one, differs.
- **VER-006** — Judgment by the independent reviewer of the delivering pull request, over an executable search: the reviewer classifies every match of `pin` from `git grep -i` over `docs/`, `AGENTS.md`, `crates/` and `packages/ui/src/`; a harness still presented as pinned fails.
- **VER-007** — Judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001; an install move, a Codex data recapture or an interface change fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Harnesses are equal.* Better is fewer places where one harness's versions are handled differently from another's; the target is none. This is never bought by accepting a release below a harness's minimum.
- **AX-002** — *Less to read.* Better is one small table of versions in place of a special constant and the wording around it. This is never bought by losing the high-consequence review of a version change.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-002 | SOW-020 OBJ-005 | REQ-001 REQ-002 REQ-008 | AC-001 | VER-001 | A below-minimum release is refused on each harness and the working version stays |
| OUT-002 | SOW-020 OBJ-005 | REQ-001 REQ-003 | AC-002 | VER-002 | A below-minimum active version is Incompatible and never started on each harness |
| OUT-003 | SOW-020 OBJ-005 | REQ-004 | AC-003 | VER-003 | Both versions reported for all three harnesses; no binding drift |
| OUT-001 | SOW-020 OBJ-005 | REQ-005 | AC-004 | VER-004 | Tested Versions equal the Interface Register's supplier versions |
| OUT-001 | SOW-020 OBJ-005 | REQ-006 | AC-005 | VER-005 | A `v0.4.0` folder reads unchanged and gains no file |
| OUT-004 | SOW-020 OBJ-005 | REQ-007 | AC-006 | VER-006 | Every `pin` match classified; none presents a harness as pinned |
| OUT-001 | SOW-020 OBJ-005 | REQ-009 CLM-001 | AC-007 | VER-007 | The delivering diff, read against CLM-001 |
