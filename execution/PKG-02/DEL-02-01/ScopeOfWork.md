---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-01
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-009, SOW-010, SOW-012, SOW-014, SOW-015, SOW-070, SOW-071, SOW-072, SOW-073, SOW-074, SOW-140]
package_objective_refs: [OBJ-004, OBJ-008, OBJ-010]
---

# Scope of Work — DEL-02-01 Harness-Agnostic Core and Harness Ports

## Purpose and Objective Traceability

In `v0.4.0` Codex is the engine's core and the other harnesses sit beside it,
so nothing stops the core from favouring one harness. This deliverable moves
the core into a crate of its own that reaches every harness through one set of
ports and cannot name an adapter, because it does not depend on one. The move
keeps the public API and its generated bindings as they are, so that every
later change to the API is a deliberate one. Codex moves onto the same ports in
`DEL-04-03`; the two form the coupled core and are examined by one shared
check.

It serves SOW-009, SOW-010, SOW-012, SOW-014 and SOW-015 under OBJ-004,
OBJ-008 and OBJ-010 (`execution/_Decomposition/DECOMPOSITION.md`, §8, §11,
§13 and §14).

- **OUT-001** — The crate `crates/core` (`chirality-engine-core`, `MOD-02`) holding the API types, the numbered events and snapshot, projects, threads and turns, workflows, and approvals and questions, with no dependency on any adapter, tool-plane, install or assembly crate or on any application or UI framework.
- **OUT-002** — The harness ports `IF-13`: `HarnessAdapter`, `HarnessInstalls` and a typed, bounded event sink, defined in `crates/core`.
- **OUT-003** — The crate `crates/adapters` (`MOD-09`), carved from `crates/engine`, with the Claude Code and Antigravity adapters on `IF-13` and the existing `mcp` module moved in as its interim home.
- **OUT-004** — The thin desktop assembly `crates/engine` (crate `chirality-engine`, `MOD-10`, `IF-17`) with the plain constructors `chirality_engine::new` and `start` and the re-export of `IF-03`; `crates/tauri` calling those constructors; the `bindings` script in `packages/ui/package.json` and its assertion in `.github/workflows/checks.yml` retargeted together.

## Deliverable Definition — Ontology

**Terms.**

- *Engine Core, Harness Ports, Coupled core, Harness, Adapter*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *API-preserving move.* Code moves between crates and the public Rust API and its generated TypeScript keep their items and their bytes, except that the constructors `Engine::new`, `Engine::new_with_native_options` and `Engine::start` are replaced by `chirality_engine::new` and `start` (`IF-17`).
- *Event sink.* The typed channel through which an adapter hands events and supplier requests to the core. It is bounded in both modes: in standard mode a full sink makes the adapter wait, so no event is dropped and no session ends; in contained mode exhaustion is reported as a `TerminationCause`.
- *Shared edit.* An edit a new adapter needs outside its own directory in `crates/adapters`: the `Harness` enum in `IF-03`, configuration and `Harness::ALL`.
- *Interim home.* `crates/adapters` holds the `mcp` module (`MOD-07`) until `DEL-05-01` carves `crates/mcp` out of it.
- *Staged exceptions.* After this deliverable and `DEL-04-03` land: the Codex-specific names in `IF-03` stay until `DEL-02-05`, and `MOD-10` wires `MOD-03` into the Codex adapter through `IF-05` until `DEL-02-04`. No temporary `pub` store module is needed in `crates/core`: `MOD-03` reads the Codex adapter's own state beside it and reaches `MOD-02` only through `IF-03`.

**Boundary.**

- **CLM-001** — Moving the Codex adapter onto the ports, removing the Codex session and the Codex `Store` from the core, and moving `MOD-03` and `IF-05` beside the Codex adapter are `DEL-04-03`'s. Replacing `harness-threads.json` with the routing index is `DEL-02-02`'s. Capability flags and the turn-delivery queue are `DEL-02-03`'s. Removing the Codex-specific names from `IF-03` is `DEL-02-05`'s. Carving `crates/install` out of the assembly is `DEL-03-02`'s. Carving `crates/mcp` and any change to the bridge's behaviour are `DEL-05-01`'s. Defining the launcher seam and the supervisor in `IF-01` is `DEL-03-03`'s. Building the conformance suite and extending `interface_data` to every harness are `DEL-04-02`'s. Replacing the JavaScript module parsers with native checks is `DEL-01-04`'s.
- **CLM-002** — A separate small `PKG-02` change lands before the coupled core and gives `.github/scripts/safety-scan.mjs` a transitional path check that holds the same floor of 16 core modules on `crates/engine/src/` while `crates/core/src/` does not exist and on `crates/core/src/` once it does. This deliverable relies on that change and does not edit the scan or its gate-attack test.
- **CLM-003** — `PKG-02` is the integration owner of the coupled core {`DEL-02-01`, `DEL-04-03`}. Its shared check is run once for the pair, at every commit of the coupled work.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `crates/core` depends on no crate of `MOD-07`, `MOD-08`, `MOD-09` or `MOD-10`, and on no application or UI framework. It has no harness-specific behaviour, and it keeps the public `Harness` enum and `Harness::ALL` in `IF-03`.
- **REQ-002** — The move is API-preserving: the generated TypeScript bindings equal those before the move, byte for byte, and equal a fresh `npm run bindings`.
- **REQ-003** — The core reaches a harness only through `IF-13`, whose `HarnessAdapter` port carries session lifecycle, supplier requests and answers, declared capabilities, assigner access ceiling (matching `DEL-04-04/CLM-001`), subagent caller, standard or contained mode, and the typed event sink. Adapters hand events and supplier requests to the core through the event sink and hold no direct `Store` handle. `HarnessInstalls` covers install state and lifecycle operations only; launches come from the `IF-01` launcher seam wired by `MOD-10`, never from `HarnessInstalls`.
- **REQ-004** — The event sink is bounded and, in standard mode, waits when full, so no event is dropped and no session ends. The port also carries the contained-mode rule that exhaustion becomes a `TerminationCause`, which DEL-06-01 puts to use.
- **REQ-005** — Every event is numbered, and every snapshot and thread read carries its last number, on every adapter. The core reads its own sequence before it requests history, so the port needs no sequence-number callback.
- **REQ-006** — Workflows are discovered in the folders the application names each time they are asked for, read with name, summary and source, and picked into a message, through the core, on every harness.
- **REQ-007** — A supplier's approval or question reaches the person through the core, and the person's answer reaches the supplier unaltered, on every harness. The core answers nothing on the person's behalf.
- **REQ-008** — The Claude Code and Antigravity adapters run on `IF-13` from `crates/adapters`, and the `mcp` module moves into `crates/adapters` with no change in behaviour and no Cargo cycle.
- **REQ-009** — `chirality_engine::new` and `start` are free functions in the crate `chirality-engine`, which re-exports `IF-03`, so a desktop application gets a complete engine from that one crate at one revision. `crates/tauri` builds its engine through them. `MOD-10` is the one place `IF-05` is wired.
- **REQ-010** — The `bindings` script and its assertion in `checks.yml` name the crate that now holds the API types, and bindings zero-drift keeps holding.
- **REQ-011** — The change corrects the live `execution/PRODUCT_STRUCTURE.md` for the Modules it carves (`MOD-02`, `MOD-07`'s interim Location, `MOD-09`, `MOD-10`, `MOD-04`), records the staged `MOD-10` to `MOD-03` edge where the boundary check reads it (`MOD-10`'s `DependsOn` and `Notes`, since it is a Cargo dependency) and the staged `IF-03` naming exception in `IF-03`'s `Notes` (since `Recorded departures` requires `MOD-NN` in `To`), and updates the Standing of PRD/REQ-010 in `docs/PRD.md`, so that no Location names a path that does not exist.
- **REQ-012** — This deliverable shall perform no act owned by another deliverable outside the coupled core: the Codex adapter, the removal of the Codex session and `Store` from the core, and the move of `MOD-03` and `IF-05` belong to coupled-core partner `DEL-04-03` (examined under the union of both scopes when integrated together); the routing index (`DEL-02-02`); capability flags and the queue (`DEL-02-03`); the harness-neutral `IF-03` names (`DEL-02-05`); `crates/install` (`DEL-03-02`); `crates/mcp` and bridge behaviour (`DEL-05-01`); the launcher seam and supervisor (`DEL-03-03`); the conformance suite and its `interface_data` extension (`DEL-04-02`); and the native boundary checks (`DEL-01-04`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — The generated TypeScript under `packages/ui/src/engine/bindings` and `packages/ui/src/engine/types.ts` at the head equals the bytes at the base of the coupled core, and equals a fresh `npm run bindings`.
- **AC-002** — The recorded Codex replays and the recorded assignment tests, `testkit::replay::assignment_access` among them, pass unchanged.
- **AC-003** — `cargo metadata` shows no dependency of `chirality-engine-core` on `crates/adapters`, `crates/engine`, any tool-plane or install crate, Tauri or any UI framework, and `Harness` and `Harness::ALL` are public in `IF-03`.
- **AC-004** — The conformance suite and the `interface_data` comparison pass on all three harnesses.
- **AC-005** — A synthetic, test-only adapter registers through `IF-13`, delivers a supplier request to the person and returns the person's answer to its supplier unaltered, and the change lists every shared edit it needed and no other.
- **AC-006** — With the sink full in standard mode, an adapter waits and every event reaches the core in order with its number; no adapter can name the core's `Store`.
- **AC-007** — The thin path and the `crates/tauri` tests pass with the engine built by `chirality_engine::new` or `start`.
- **AC-008** — At the head, the boundary check passes on the corrected `execution/PRODUCT_STRUCTURE.md`, and the safety scan's core-layering check passes with its transitional floor. The core-layering part is retired in `DEL-02-04`, which retired that check; the boundary check part stands.
- **AC-009** — On a joint integration PR of the coupled core {`DEL-02-01`, `DEL-04-03`}, the diff performs none of the acts outside the union of both scopes (each member's exclusions apply to its own contribution and never reject its coupled partner's required half), does not edit `.github/scripts/safety-scan.mjs` or its gate-attack test (CLM-002), and keeps the `MustHold` of `IF-03`, `IF-13` and `IF-17`.

## Production and Verification Method — Praxeology

**Method choices.**

- Crates hold the boundaries: the core cannot name a harness because Cargo gives it no adapter to depend on.
- The move is made with no change in behaviour first; any change in behaviour belongs to a later Deliverable with its own criteria.
- The coupled core's shared check runs at every commit of the coupled work, and each reviewer of the delivering pull request runs the decisive checks (AC-001, AC-002) at the reviewed commit, because the change touches generated API contracts and turn-session lifecycle.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference (the generated bindings at the coupled core's base commit) and executable check (bindings zero-drift): fails when any API type, field or variant changed in the move.
- **VER-002** — AC-002, comparison with a named reference (the recorded Codex transcripts under `crates/engine/fixtures/codex` and the recorded assignment tests at the base commit, run unchanged): fails when the move altered what the engine sends or how it maps what Codex returns.
- **VER-003** — AC-003, executable check (observes the dependency graph `cargo metadata` reports and compiles a use of `Harness::ALL` against `IF-03`): fails when the core gains an edge to an adapter, tool-plane, install, assembly or framework crate, or loses the public enum.
- **VER-004** — AC-004, executable check (the conformance suite and `interface_data` on recorded frames of each harness): fails when an adapter behaves differently on the ports than before the move, or replay data no longer matches.
- **VER-005** — AC-005, executable check (a test-only adapter driven through `IF-13`) and judgment by the independent reviewer of the delivering pull request (reads the list of shared edits against the diff): fails when a supplier request cannot pass through the ports unaltered, or a new adapter needs an edit the list omits.
- **VER-006** — AC-006, executable check (fills the sink in standard mode and observes the adapter wait and the numbered events arrive in order; a compile-fail test names the `Store` from `crates/adapters`): fails when an event is dropped, a session ends on a full sink, or an adapter can reach the `Store`.
- **VER-007** — AC-007, executable check (`thin-path.mjs --stage all` and `cargo test -p chirality-engine-tauri`): fails when the assembly does not give a complete engine through its constructors.
- **VER-008** — AC-008, executable check (the boundary check of `DEL-01-01` and `.github/scripts/safety-scan.mjs` at the head): fails when a Location names a missing path or a dependency runs against the recorded order. Its core-layering floor is retired in `DEL-02-04` with the check.
- **VER-009** — AC-009, judgment by the independent reviewer of the delivering pull request: reads the joint coupled-core diff against the union of `DEL-02-01` and `DEL-04-03` scopes (applying each member's CLM-001 exclusions to its own contribution without rejecting its partner's half) and against CLM-002, and examines the change against the `MustHold` of `IF-03`, `IF-13` and `IF-17` in `execution/PRODUCT_STRUCTURE.md` and `execution/_Decomposition/DECOMPOSITION.md` §12; fails when the diff does an act outside the coupled core, edits its own gate, or breaks a `MustHold`.

## Governing Values and Decisions — Axiology

- **AX-001** — *Neutrality held by the build graph.* Better is more of the core's independence from any harness held by Cargo rather than by a scan or by review. This is never bought by changing the public API during the move.
- **AX-002** — *Less in the core.* Better is a core that holds only what every harness shares, with fewer places a new adapter must edit. This is never bought by dropping a numbered event, a supplier request or an unchanged replay.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-010 OBJ-010 | REQ-002 | AC-001 | VER-001 | Bindings byte-equal to the pre-move bytes and to a fresh generation |
| OUT-001 | SOW-009 OBJ-004 | REQ-003 REQ-005 | AC-002 | VER-002 | Recorded Codex and assignment replays pass unchanged |
| OUT-001 | SOW-009 SOW-010 OBJ-004 OBJ-010 | REQ-001 | AC-003 | VER-003 | `cargo metadata` shows the core with no adapter, assembly or framework edge |
| OUT-003 | SOW-009 SOW-012 SOW-014 OBJ-004 OBJ-008 | REQ-005 REQ-006 REQ-008 | AC-004 | VER-004 | Conformance suite and `interface_data` pass on all three harnesses |
| OUT-002 | SOW-015 OBJ-004 OBJ-008 | REQ-003 REQ-007 | AC-005 | VER-005 | The synthetic adapter's request and answer pass unaltered; the shared-edit list matches the diff |
| OUT-002 | SOW-012 OBJ-004 | REQ-003 REQ-004 | AC-006 | VER-006 | A full sink waits with no event lost; the `Store` is unreachable from adapters |
| OUT-004 | SOW-010 OBJ-010 | REQ-009 REQ-010 | AC-007 | VER-007 | The thin path and Tauri tests pass on the new constructors |
| OUT-004 | SOW-010 OBJ-010 | REQ-011 CLM-002 | AC-008 | VER-008 | Boundary check and safety scan pass at the head |
| OUT-004 | SOW-009 OBJ-004 | REQ-012 CLM-001 CLM-002 CLM-003 | AC-009 | VER-009 | The delivering diff, read against CLM-001, CLM-002 and the `MustHold` of IF-03, IF-13 and IF-17 |
