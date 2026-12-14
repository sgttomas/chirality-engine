---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-03
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-009, SOW-070, SOW-071, SOW-084, SOW-140]
package_objective_refs: [OBJ-004, OBJ-005]
---

# Scope of Work — DEL-04-03 Codex Adapter on the Harness Ports

## Purpose and Objective Traceability

In `v0.4.0` Codex is the engine's core: its session, wire client and store
are where projects, threads and turns live, and Claude Code and Antigravity
are added beside it. While that holds, no harness is equal and every change to
the core is a change to Codex. This deliverable moves Codex beneath the
harness ports as an adapter like the other two, so the core holds no Codex
code and reaches Codex only through the ports. It is the Codex half of the
coupled core: it fills the ports `DEL-02-01` defines, and the two are
examined by one shared check, because the ports must fit Codex's shared
app-server and the session-per-thread harnesses at once.

It serves SOW-009 under OBJ-004 (`execution/_Decomposition/DECOMPOSITION.md`
§3 Engine Core and API, §4, §8 phase 2, §11, §14 Coupled core).

- **OUT-001** — The Codex adapter in `crates/adapters` (`codex/`): the Codex session, JSON-RPC wire client, app-server restart, account and history, beneath `IF-13`, emitting through the core's event sink with no direct `Store` handle.
- **OUT-002** — The core with no Codex code: the Codex session and the Codex `Store` removed from `MOD-02`, and the core's Cargo dependencies naming no adapter.
- **OUT-003** — Thread assignment (`MOD-03`) and `IF-05` moved beside the Codex adapter for phases 2–3, wired once in the desktop assembly, with the staged exceptions recorded in the live `execution/PRODUCT_STRUCTURE.md`.

## Deliverable Definition — Ontology

**Terms.**

- *Harness ports* (`IF-13`), *event sink*, *launcher seam* (`IF-01`), *desktop assembly* (`MOD-10`): as `execution/_Decomposition/DECOMPOSITION.md` §11–§12 define them.
- *Codex code.* Any type, function or constant that speaks the Codex app-server wire, holds Codex session state, or names a Codex method, notification or setting. The staged `IF-03` naming exception of §11 (`codex_home`, `codex_settings`, the single `account` and `models`, dual `ThreadSummary` settings) is public API naming, not Codex code, and stays until `DEL-02-05`.
- *API-preserving move.* A change after which the public Rust API and its generated TypeScript bindings are byte-identical to before it.
- *Staged exceptions.* Two temporary dependencies recorded in §11: the desktop assembly wiring `MOD-03` into the Codex adapter through `IF-05`, and the staged `IF-03` naming. No temporary `pub` store module of the core is needed: `MOD-03` reads `ThreadEntry` and `is_idle` from the Codex adapter's own store beside it.

**Boundary.**

- **CLM-001** — Defining `IF-13`, carving the core and adapter crates, moving Claude Code and Antigravity onto the ports, the interim home of `mcp`, and the desktop assembly with `IF-17` are `DEL-02-01`'s. Replacing `harness-threads.json` and the Codex-only thread routing with the routing index is `DEL-02-02`'s. Capability flags are `DEL-02-03`'s. Harness-neutral API naming is `DEL-02-05`'s. Removing `MOD-03`, `IF-05` and `dynamicTools` for `chirality` is `DEL-02-04`'s. The access ceiling in each adapter is `DEL-04-04`'s. Moving Codex application tools onto MCP is `DEL-05-02`'s. Codex contained mode is `DEL-06-01`'s. The frame transport seam and launcher seam are `DEL-03-03`'s.
- **CLM-002** — The small gate change that makes the safety scan's floor of 16 core modules follow the core into `crates/core/src/` lands before this deliverable and is `PKG-02`'s. Integrating the coupled core and running its shared check is `PKG-02`'s, as integration owner.
- **CLM-003** — The move changes no behaviour a person, an application or Codex can observe: the same requests reach Codex, the same events and snapshot reach the application, and every recorded replay passes as it did.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The Codex session, wire client, restart, account and history live in the Codex adapter in `crates/adapters` and are reached by the core only through `IF-13`.
- **REQ-002** — The Codex adapter emits through the core's bounded event sink and holds no direct `Store` handle (`IF-13` `MustHold`). In standard mode a full sink makes it wait; no event is dropped and no session ends.
- **REQ-003** — A Codex read needs no sequence-number callback: the core reads its own sequence before it asks the adapter for history, and every event after that number is applied over the history returned (`PRD/REQ-014`).
- **REQ-004** — A Codex request for approval or a question reaches the person through the port, and the person's answer reaches Codex unaltered.
- **REQ-005** — The Codex app-server is launched only through the `IF-01` launcher seam wired by the desktop assembly, never through `HarnessInstalls`, and one app-server still serves every Codex thread, with restart, thread listing, fork and steer as before.
- **REQ-006** — The core contains no Codex code, its Cargo dependencies name no adapter crate, and the Codex `Store` is gone from it.
- **REQ-007** — `MOD-03` sits beside the Codex adapter and implements `IF-05`; the desktop assembly wires it once, and the Codex adapter reaches `MOD-03` nowhere else (`IF-05` `MustHold`). An application still cannot take the reserved namespace.
- **REQ-008** — `MOD-03` reaches the core only through `IF-03`, the core's `Store` stays crate-private, and the code carries no workaround comment. The live `execution/PRODUCT_STRUCTURE.md` records the `MOD-10` to `MOD-03` edge and drops the `crates/engine/src/lib.rs` departure, in this change.
- **REQ-009** — The move is API-preserving: the generated TypeScript bindings equal the pre-move bytes and a fresh generation.
- **REQ-010** — The recorded Codex replays, the assignment replays (`testkit::replay::assignment_access` and the other recorded assignment tests) and the `crates/embedded` tests pass unchanged. The in-place half of the move edits no test or recorded file; the crate cut edits no recorded file, no `crates/embedded` test and no scenario body or assertion, and changes the testkit only in `use` paths and narrow engine construction.
- **REQ-011** — Every module the move writes stays within about 600 lines and does one job.
- **REQ-012** — This deliverable shall perform no act owned by another deliverable outside the coupled core: the ports, crates, Claude Code and Antigravity adapters and assembly belong to coupled-core partner `DEL-02-01` (examined under the union of both scopes when integrated together); the routing index (`DEL-02-02`), capability flags (`DEL-02-03`), harness-neutral naming (`DEL-02-05`), removal of `MOD-03` and `IF-05` (`DEL-02-04`), the access ceiling (`DEL-04-04`), Codex tools on MCP (`DEL-05-02`), Codex contained mode (`DEL-06-01`) and the transport and launcher seams (`DEL-03-03`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the head commit, the generated TypeScript bindings are byte-identical to those at the commit before the coupled core, and to a fresh `npm run bindings`.
- **AC-002** — Every recorded Codex replay, every recorded assignment test and every `crates/embedded` test passes with its recorded data, its `crates/embedded` test files and its scenario bodies and assertions unchanged from the commit before the coupled core; the testkit's only changes are `use` paths and narrow engine construction.
- **AC-003** — The conformance suite and `interface_data` pass on all three harnesses at the head commit.
- **AC-004** — `cargo metadata` shows no dependency of the core crate on `crates/adapters`, and the core's source holds no Codex code outside the staged `IF-03` naming exception.
- **AC-005** — In the Codex adapter, no code path writes engine state except through the event sink, and a sink held full makes the adapter wait without losing an event, shown by a test.
- **AC-006** — A Codex approval and a Codex question reach the person through the port, and the person's answers reach Codex unaltered, in recorded replay.
- **AC-007** — The Codex adapter names `MOD-03` only through `IF-05`, the assembly wires `IF-05` in exactly one place, and the live `execution/PRODUCT_STRUCTURE.md` records the staged edge and passes the boundary check.
- **AC-008** — The independent review of the coupled core finds the move preserves the shape of `IF-06` (`assign`, `message`, `threads`, `read`, `close`) and its `MustHold` on Codex.
- **AC-009** — No module the move writes exceeds about 600 lines, and on a joint integration PR of the coupled core {`DEL-02-01`, `DEL-04-03`}, the diff performs no act outside the union of both scopes (each member's CLM-001 exclusions apply to its own contribution and never reject its coupled partner's required half).

## Production and Verification Method — Praxeology

**Method choices.**

- Move code with its tests, not rewrite it, so recorded replays judge the move unchanged.
- Split the Codex `Store` into the core's own state and the adapter's private Codex state; nothing Codex-specific remains in what the core stores.
- Land together with `DEL-02-01` under one integration, because neither half can be examined without the other.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference: the generated bindings at the commit before the coupled core, and a fresh generation by the reviewer at the reviewed commit; a changed public type differs byte for byte.
- **VER-002** — AC-002, executable check: observes the recorded Codex, assignment and embedded test results with `git diff` showing their files untouched; a move that alters a request or event fails a replay.
- **VER-003** — AC-003, executable check: observes the conformance suite and `interface_data` on all three harnesses; a port that does not fit the session-per-thread harnesses fails there.
- **VER-004** — AC-004, executable check plus judgment by the independent reviewer: `cargo metadata` observes the core crate's dependencies, and the reviewer reads the core's source for Codex code outside the named exception; a core that still depends on adapters or holds the Codex wire fails.
- **VER-005** — AC-005, executable check: observes the adapter under a sink held full, then released, against the full event sequence; an adapter that drops, reorders or bypasses the sink fails.
- **VER-006** — AC-006, executable check: observes the requests and answers in recorded approval and question replays at the port; an answer altered or answered by the adapter fails.
- **VER-007** — AC-007, executable check: the boundary check observes the live structure file and the dependencies it records; a second path from the Codex adapter to `MOD-03` fails it.
- **VER-008** — AC-008, judgment by the independent reviewer of the coupled core: reads the moved `MOD-03` and its replays against `IF-06`'s `MustHold`; an assigned Codex thread able to start above its assigner's access fails.
- **VER-009** — AC-009, executable check plus judgment by the independent reviewer: the module-size check observes line counts, and the reviewer reads the joint coupled-core diff against the union of `DEL-02-01` and `DEL-04-03` scopes (applying each member's CLM-001 exclusions to its own contribution without rejecting its partner's half); an oversized module or an act outside the coupled core (such as changing Claude Code's behaviour beyond moving it onto `IF-13`) fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Subtraction from the core.* Better is less Codex in the core; the target is none. This is never bought by a change in what Codex, the application or the person observes.
- **AX-002** — *A move, not a rewrite.* Better is a diff whose product changes are moves the recorded replays already judge. This is never bought by editing a replay or a test to fit the new shape.
- **AX-003** — *Temporary edges stay visible.* Better is fewer staged exceptions, each recorded where the boundary check reads it. This is never bought by a dependency the structure file does not record.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-009 OBJ-004 | REQ-009 CLM-003 | AC-001 | VER-001 | Bindings equal to the pre-move bytes and a fresh generation |
| OUT-001 | SOW-009 OBJ-004 | REQ-001 REQ-005 REQ-010 CLM-003 | AC-002 | VER-002 | Recorded Codex, assignment and embedded tests pass with their files untouched |
| OUT-001 | SOW-009 OBJ-004 | REQ-001 CLM-003 | AC-003 | VER-003 | Conformance and `interface_data` pass on all three harnesses |
| OUT-002 | SOW-009 OBJ-004 | REQ-006 | AC-004 | VER-004 | `cargo metadata` output and the core's source read against the exception |
| OUT-001 | SOW-009 OBJ-004 | REQ-002 REQ-003 | AC-005 | VER-005 | Full-sink test with the complete event sequence |
| OUT-001 | SOW-009 OBJ-004 | REQ-004 | AC-006 | VER-006 | Approval and question replays at the port |
| OUT-003 | SOW-009 OBJ-004 | REQ-007 REQ-008 | AC-007 | VER-007 | Boundary check pass on the live structure file |
| OUT-003 | SOW-009 OBJ-004 | REQ-007 REQ-010 | AC-008 | VER-008 | Review record against `IF-06` `MustHold` |
| OUT-002 | SOW-009 OBJ-004 | REQ-011 REQ-012 CLM-001 CLM-002 | AC-009 | VER-009 | Size check pass and the diff read against CLM-001 |
