---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-05
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-009, SOW-010, SOW-068, SOW-075, SOW-102, SOW-148, SOW-149]
package_objective_refs: [OBJ-004, OBJ-010]
---

# Scope of Work — DEL-02-05 Harness-Neutral Public API

## Purpose and Objective Traceability

After the coupled core, Codex is no longer the core, but the public API still
speaks as if it were: a Codex home and settings in the configuration, one
account and one model list, two sets of settings on a thread summary, and
separate operations to start and send on Codex and on the other harnesses. An
application should reach every harness through the same operations and see a
harness differ only where a capability flag says so. This deliverable makes
the API harness-neutral, adds the harness-neutral access type that the access
ceiling uses, and closes the staged `IF-03` naming exception.

It serves SOW-009 and SOW-010 under OBJ-004 and OBJ-010
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §11, §13 and §14).

- **OUT-001** — `IF-03` with no Codex-specific names: `codex_home`, `codex_settings`, the single `account` and `models`, the two sets of settings on `ThreadSummary`, and the separate Codex and native start and send operations removed or replaced by forms that apply to any harness.
- **OUT-002** — A harness-neutral access type in `IF-03`, accepted when a thread starts on any harness.
- **OUT-003** — Regenerated bindings, and `crates/tauri`, `packages/ui`'s client and parts, the adapters and the assembly updated to the new API.
- **OUT-004** — The live `execution/PRODUCT_STRUCTURE.md` with the staged `IF-03` naming exception removed from `IF-03`'s `Notes`, and the documents that describe the API updated.

## Deliverable Definition — Ontology

**Terms.**

- *Harness-specific name.* A public type, field, variant or operation of `IF-03` whose name or meaning applies to one harness. The `Harness` enum's variants and the values of a harness's capability declaration are not harness-specific names: they are how a harness is named and how its differences are declared.
- *Harness-neutral access type.* One `IF-03` type for the access a thread runs with, able to express each harness's access levels, to say that a level is unknown, and to be compared so that a thread's access can be checked against its assigner's.
- *Staged `IF-03` naming exception.* The staged exception recorded in `IF-03`'s `Notes` (not in the `Recorded departures` table, which parses `MOD-NN` edges) under which `codex_home`, `codex_settings`, the single `account` and `models`, and the two sets of `ThreadSummary` settings stay in `IF-03` after the coupled core.

**Boundary.**

- **CLM-001** — Mapping each harness's access settings onto the access type and enforcing the assigner's ceiling are `DEL-04-04`'s. Generating the IPC command lists from one operation declaration is `DEL-07-01`'s. The interface's offering of actions by capability is `DEL-07-03`'s, and its harness lifecycle views are `DEL-07-02`'s. Capability flags are `DEL-02-03`'s. Minimum and Tested Version fields in `IF-03` are `DEL-03-01`'s.
- No deprecated alias or compatibility form of a removed name is kept (PRD §6).

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `IF-03` has no harness-specific name. Each name listed in OUT-001 is removed or replaced by a form that applies to any harness, and no other harness-specific name is added.
- **REQ-002** — One common operation starts a thread on a named harness. One common send starts a turn or handles a busy thread by steering or queueing as declared. Every harness offers the same option to request a new turn only if idle. Behaviour differs only where the capability declaration says so.
- **REQ-003** — A thread's settings and a harness's account and models are reported per harness, in one form for every harness.
- **REQ-004** — `IF-03` offers the harness-neutral access type, and the operation that starts a thread accepts it on every harness.
- **REQ-005** — The public `Harness` enum and `Harness::ALL` remain in `IF-03`.
- **REQ-006** — Nothing crosses between engine and interface as hand-built JSON: the bindings are regenerated with `npm run bindings`, and the interface's client and parts use only what the regenerated bindings expose.
- **REQ-007** — The Tauri commands, `COMMANDS`, the permission set in `crates/tauri/permissions/engine.toml` and `packages/ui/src/engine/commands.ts` keep naming the same set of operations, one to one, after the change.
- **REQ-008** — The change removes the staged `IF-03` naming exception from `IF-03`'s `Notes` in the live `execution/PRODUCT_STRUCTURE.md` and updates `docs/harnesses.md` and `docs/PRD.md` where they name a removed form.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: access mapping and the ceiling per adapter (`DEL-04-04`), the generated command lists (`DEL-07-01`), the interface's actions by capability (`DEL-07-03`) and its lifecycle views (`DEL-07-02`), capability flags (`DEL-02-03`), and version fields (`DEL-03-01`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — None of the names listed in OUT-001 remains in the public Rust API or the generated bindings.
- **AC-002** — No public item of `IF-03` or of the generated bindings, apart from the `Harness` enum's variants and capability values, is named for or applies to only one harness.
- **AC-003** — On each of the three harnesses, the same operations start a thread and send to it, and the start accepts the access type. The conditional start uses the same operation and result type on all three.
- **AC-004** — `Harness` and `Harness::ALL` are public in `IF-03`.
- **AC-005** — The bindings equal a fresh `npm run bindings`, the interface typechecks, and `npm run consumer` passes.
- **AC-006** — The four command lists of `IF-07` name the same set, and the thin path passes.
- **AC-007** — The boundary check passes on the corrected `execution/PRODUCT_STRUCTURE.md`, whose `IF-03` `Notes` no longer record the staged naming exception.
- **AC-008** — The delivering change performs none of the acts CLM-001 assigns elsewhere, keeps no alias of a removed name, and keeps the `MustHold` of `IF-03`.

## Production and Verification Method — Praxeology

**Method choices.**

- The API is changed once, in Rust; the bindings follow by generation, and every consumer in this repository is updated in the same change.
- A removed name is removed, not deprecated: each application pins one engine revision and updates when it adopts a newer one.
- Each reviewer of the delivering pull request runs AC-001, AC-002 and AC-005 at the reviewed commit, because the change is to the generated API and the Tauri IPC contract.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference (the list of harness-specific names in `execution/_Decomposition/DECOMPOSITION.md` §11 and in `Deliverables.csv` for this deliverable, searched in the public Rust API and the bindings): fails when any listed name survives.
- **VER-002** — AC-002, executable check (searches the public Rust API and the generated bindings for items whose names contain a harness's name, outside the `Harness` enum and capability values) and judgment by the independent reviewer of the delivering pull request (reads each remaining public item for meaning that applies to one harness): fails when a harness-specific item remains or is added under a neutral name.
- **VER-003** — AC-003, executable check. Replay a conformance scenario for each harness that starts a thread with an access value and sends to it through the same operations. Fail if any harness needs a different operation or rejects the access type. Keep those ordinary sends and repeat the exchange under conditional admission on each harness. Compare the returned turn ID with the turn that ran.
- **VER-004** — AC-004, executable check (compiles a use of `Harness::ALL` against `IF-03`): fails when the enum or its list is no longer public.
- **VER-005** — AC-005, executable check (bindings zero-drift, `npm run typecheck` and `npm run consumer` in `packages/ui`): fails when the bindings drift, the interface uses a removed name, or a clean consumer cannot build the package.
- **VER-006** — AC-006, executable check (the existing `IF-07` command-set check and `thin-path.mjs --stage all`): fails when one command list disagrees with another or the path from engine to interface breaks.
- **VER-007** — AC-007, executable check (the boundary check of `DEL-01-01` on the corrected structure file) plus judgment reading `IF-03`'s `Notes`: fails when the staged naming exception is still recorded or the structure disagrees with the tree.
- **VER-008** — AC-008, judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001, looks for kept aliases, and examines the change against the `MustHold` of `IF-03` in `execution/_Decomposition/DECOMPOSITION.md` §12; fails when the diff does another deliverable's act, keeps a removed name in another form, or breaks the `MustHold`.

## Governing Values and Decisions — Axiology

- **AX-001** — *One API for every harness.* Better is fewer public names an application must learn, with every operation applying to every harness. This is never bought by hiding a difference a supplier really has: that difference is declared by a capability flag.
- **AX-002** — *Subtraction.* Better is a smaller public API after the change than before it, with removed forms deleted rather than kept as aliases. This is never bought by an operation an application or the interface still needs.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-009 OBJ-004 | REQ-001 REQ-003 | AC-001 | VER-001 | No listed Codex-specific name in the Rust API or bindings |
| OUT-001 | SOW-009 OBJ-004 | REQ-001 | AC-002 | VER-002 | No public item that applies to one harness, by search and by reading |
| OUT-002 | SOW-009 OBJ-004 | REQ-002 REQ-004 | AC-003 | VER-003 | Each harness starts, sends and conditionally admits or withholds a turn through the same operations with the access type |
| OUT-001 | SOW-009 OBJ-004 | REQ-005 | AC-004 | VER-004 | `Harness::ALL` compiles against the public API |
| OUT-003 | SOW-010 OBJ-010 | REQ-006 | AC-005 | VER-005 | Bindings without drift; typecheck and consumer check pass |
| OUT-003 | SOW-010 OBJ-010 | REQ-007 | AC-006 | VER-006 | The four command lists agree and the thin path passes |
| OUT-004 | SOW-010 OBJ-010 | REQ-008 | AC-007 | VER-007 | Boundary check passes with the staged naming exception gone from `IF-03` `Notes` |
| OUT-004 | SOW-009 OBJ-004 | REQ-009 CLM-001 | AC-008 | VER-008 | The delivering diff, read against CLM-001 and the `MustHold` of IF-03 |
