---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-05-01
package_id: PKG-05
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-028, SOW-029, SOW-031, SOW-085, SOW-086, SOW-087, SOW-088, SOW-093, SOW-094, SOW-144, SOW-145]
package_objective_refs: [OBJ-006]
---

# Scope of Work — DEL-05-01 Tool Plane Module and Per-Caller Leases

## Purpose and Objective Traceability

An application's tools reach every harness through one loopback MCP endpoint,
and a call can be trusted only as far as the endpoint knows which thread made
it and under which turn. This deliverable gives the tool plane its own crate
and makes admission per caller: each call is admitted only under the calling
thread's own turn lease, reaches its handler with thread, turn and project
typed, and is refused when its caller cannot be named. It also states the
memory the endpoint's encoding may take and records an allocation baseline
early, so that later contained work starts from a measured figure rather than
an estimate.

It serves SOW-028, SOW-029 and SOW-031 under OBJ-006
(`execution/_Decomposition/DECOMPOSITION.md` §8, §13 and §14; IF-10).

- **OUT-001** — The crate `crates/mcp` (MOD-07), carved out of `crates/adapters`, serving IF-10 with its `MustHold` as the decomposition states it.
- **OUT-002** — Per-caller turn leases and caller attribution: one shared-process endpoint per Codex app-server and one session-bound endpoint per Claude Code or Antigravity session.
- **OUT-003** — The `0..N` namespace catalog in IF-03 with the reserved-namespace check, and typed thread, turn and project on every admitted call, with the generated bindings regenerated.
- **OUT-004** — Bounded encoding buffers with their reservation stated, and a cross-thread counting-allocator baseline over the bridge and one adapter.

## Deliverable Definition — Ontology

**Terms.**

- *Tool plane.* MOD-07: transport-stateless Streamable HTTP MCP (`POST /mcp`, JSON responses, no SSE, no stdio child processes) served on loopback by `mcp::Bridge` (IF-10).
- *Caller.* The engine thread on whose behalf a supplier sends a call.
- *Shared-process endpoint.* One endpoint per Codex app-server, serving every thread of that process. The caller is named by the `_meta.threadId` Codex sends on each call.
- *Session-bound endpoint.* One endpoint per Claude Code or Antigravity session. The caller is that session's thread.
- *Per-caller turn lease.* A `TurnLease` taken with `begin` for one thread's running turn. It admits only that thread's calls; `deactivate`, Stop, turn completion and shutdown withdraw it.
- *Unidentified subagent call.* A call on a session-bound endpoint from a Native Subagent that the supplier does not name on the call.
- *Request-ID reuse.* An admitted `tools/call` whose JSON-RPC `id` equals an earlier admitted one from the same caller on the same tool server, keyed `(caller, server, id)`.
- *Namespace.* A named tool set in a session. A session carries `0..N`; `chirality` is reserved for the engine.
- *Encoding reservation.* The bytes the endpoint may hold to decode one request and encode its response, stated as a function of the endpoint's configured limits.
- *Allocation baseline.* Peak and retained bytes counted by a global counting allocator, across every thread, during a fixed bridge workload and one fixed turn on one adapter.

**Boundary.**

- **CLM-001** — Wiring Codex's thread start, resume and fork to the shared-process endpoint, and per-tool approval, are `DEL-05-02`'s. External MCP servers and their auth callback are `DEL-05-03`'s. Serving the `chirality` namespace over the tool plane and refusing a nested `assign` from an identified subagent are `DEL-02-04`'s. Reporting a bridge refusal to a contained session's `TerminationCause` owner, and the memory checks of contained sessions, are `DEL-06-01`'s.
- What a tool means, who may call it and what its outcome is belong to the application. The engine admits, attributes and delivers a call; it does not authorize it.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The tool plane is the crate `crates/mcp`. Among workspace crates it depends only on `crates/core`; `crates/adapters` depends on it; there is no Cargo cycle; and no `mcp` module remains in `crates/adapters`.
- **REQ-002** — The endpoint listens on loopback only. Its bearer is private to one supplier process or session, compared in constant time, registered only with that supplier, and absent from the endpoint's formatting and serialization, from logs and from engine persistence. Discovery is admitted before the first prompt. Payload size, concurrent calls and call time are bounded.
- **REQ-003** — A shared-process endpoint resolves each call's caller from `_meta.threadId` and admits it only under that thread's own active lease. A call whose `_meta.threadId` is missing or names no thread of that app-server is refused; the endpoint never falls back to a default thread. Concurrent threads in different projects are each admitted under their own lease, and a subagent thread's call is admitted under its own lease after its parent's turn has ended.
- **REQ-004** — A session-bound endpoint takes thread and turn from its session's active lease, and attributes an unidentified subagent call to the session's (parent) thread.
- **REQ-005** — A call is refused once its turn's lease is withdrawn, including a request whose body arrives after Stop and would otherwise cross into the same thread's next turn.
- **REQ-006** — Request-ID reuse is refused per `(caller, server, id)`: a repeated `id` from one caller on the same tool server is refused, and equal `id`s from two different callers are both admitted.
- **REQ-007** — Every admitted call reaches its handler with typed thread, turn and project, the project never absent, and with its raw arguments kept exactly as sent, duplicate keys included.
- **REQ-008** — Revocation (lease withdrawal, Stop or `close`) refuses new calls and drops any pending bridge handler future so `close` returns promptly once every connection and bridge-held handler future has been dropped, even if a handler future would otherwise stay pending indefinitely; separately admitted application domain work retains custody and completes independently of the dropped bridge future.
- **REQ-009** — A session carries `0..N` namespaces declared in IF-03 over the one endpoint. An application that declares a reserved namespace gets a typed refusal before any supplier is started with it.
- **REQ-010** — An endpoint lives as long as its supplier process or session. After a Codex app-server restarts, its threads' calls are admitted under their own leases on the endpoint serving the new process, and the previous endpoint admits nothing.
- **REQ-011** — Encoding buffers are bounded, their reservation is stated in IF-10 as a function of the endpoint's limits, and no request or response makes them exceed it.
- **REQ-012** — A counting global allocator measures the allocation baseline across every thread, and the delivering change records the figure.
- **REQ-013** — The delivering change corrects MOD-07's row and IF-10's definer in `execution/PRODUCT_STRUCTURE.md`, regenerates the bindings with `npm run bindings`, and updates the wording of `docs/harnesses.md` that it makes untrue.
- **REQ-014** — This deliverable shall perform no act owned by another deliverable: wiring Codex threads to the endpoint and per-tool approval (`DEL-05-02`), external MCP servers (`DEL-05-03`), the `chirality` namespace on the tool plane and refusing a nested `assign` (`DEL-02-04`), and contained refusal reporting and contained memory checks (`DEL-06-01`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — `cargo metadata` at the delivering commit shows `crates/mcp` depending on `crates/core` and on no other workspace crate, `crates/adapters` depending on `crates/mcp`, and no `mcp` module in `crates/adapters`.
- **AC-002** — The bridge tests in `crates/mcp` show a non-loopback bind refused, a wrong or absent bearer refused, the bearer absent from `Debug` output and from logs captured during the tests, discovery answered before the first prompt, and an oversized payload, a call over the concurrency limit and a call over the time limit each refused.
- **AC-003** — On a shared-process endpoint, two threads in different projects calling concurrently are each admitted under their own lease with their own project; a subagent thread's call after its parent's turn has ended is admitted under the subagent's lease; and a call with missing `_meta.threadId`, and one naming an unknown thread, are each refused.
- **AC-004** — On a session-bound endpoint, thread and turn come from the session's lease, and a call carrying no subagent identity is attributed to the session's thread.
- **AC-005** — A request whose body arrives after Stop, while the same thread's next turn is running, is refused.
- **AC-006** — Equal request IDs from two callers are both admitted, and a repeated ID from one caller on the same tool server is refused.
- **AC-007** — Every admitted call's handler receives typed thread, turn and project and byte-identical raw arguments, duplicate keys included; on revocation or `close`, the bridge drops a permanently pending handler future and `close` returns promptly once every bridge-held future is dropped, while separately admitted application domain work spawned by that call retains custody and still finishes independently.
- **AC-008** — A session serves two application namespaces on one endpoint, and declaring the reserved `chirality` namespace yields a typed refusal before any supplier starts.
- **AC-009** — After a Codex app-server restart, a thread's call is admitted on the new process's endpoint, and the previous endpoint's address and bearer admit nothing.
- **AC-010** — Under maximum-size requests and responses, peak counted bytes held by the endpoint's encoding stay within the reservation IF-10 states, and the allocation baseline figure is recorded in the delivering pull request.
- **AC-011** — Bindings equal a fresh `npm run bindings`, and the boundary check passes with MOD-07 located at `crates/mcp`.
- **AC-012** — An independent reviewer finds the change meets every IF-10 `MustHold` condition this deliverable brings into force, changes IF-03 only by the namespace catalog and typed caller fields, and performs no act CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- `crates/mcp` is made by moving the existing `mcp` module out of `crates/adapters`, not by rewriting it beside the old one; the old location is deleted in the same change.
- Caller resolution is one function per endpoint kind, chosen when the endpoint is created, so a shared-process endpoint can never take the session-bound path or the reverse.
- The counting allocator is a `#[global_allocator]` in a dedicated test binary, counting every thread, as `crates/embedded/tests/embedded_memory.rs` does.
- Pull requests replay recorded supplier frames; real-runtime runs of the same scenarios are local and at release.
- Each source file stays under about 600 lines.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (observes the workspace dependency graph from `cargo metadata` and the source tree): fails an implementation whose `crates/mcp` depends on an adapter, install or anchor crate, or that leaves a second `mcp` module in `crates/adapters`.
- **VER-002** — AC-002, executable check (observes the bridge's responses and captured log and `Debug` output in `crates/mcp` tests): fails an implementation that binds a non-loopback address, admits a wrong bearer, prints the bearer, refuses discovery before the first prompt, or admits a call past a stated bound.
- **VER-003** — AC-003, executable check (observes admission, the lease used and the project delivered on a shared-process endpoint driven with Codex-shaped `_meta.threadId` requests and with recorded Codex `0.174.0` frames): fails an implementation that admits under one shared lease, falls back to a default thread when `_meta.threadId` is missing or unknown, or refuses a subagent whose parent's turn has ended.
- **VER-004** — AC-004, executable check (observes the thread and turn delivered on a session-bound endpoint for recorded Claude Code and Antigravity frames, including a subagent call): fails an implementation that refuses an unidentified subagent call or attributes it to anything but the session's thread.
- **VER-005** — AC-005, executable check (observes admission of a request whose body is held back past Stop and released during the next turn): fails an implementation that checks the lease only when the request's headers arrive.
- **VER-006** — AC-006, executable check (observes admission of equal JSON-RPC ids from two callers on one shared-process endpoint, and of a repeat from one caller on the same tool server): fails an implementation keyed on `id` alone, which refuses the second caller, or one with no reuse check.
- **VER-007** — AC-007, executable check (observes the typed call each handler receives, its raw argument bytes, and two independent revocation outcomes: a permanently pending handler future dropped so `close` returns promptly, and separately admitted application domain work spawned before revocation still running to completion): fails an implementation with an optional project, re-serialized arguments, a `close` that hangs on a pending handler future or returns before dropping it, or bridge revocation that terminates the application's independent domain work.
- **VER-008** — AC-008, executable check (observes tool discovery across two namespaces on one endpoint and the result of declaring `chirality`): fails an implementation limited to one application namespace or one that lets an application take the reserved name.
- **VER-009** — AC-009, executable check (observes admission on the endpoints before and after a Codex app-server restart in a scratch Codex home): fails an implementation that keeps the old endpoint alive or loses the thread's lease on the new one.
- **VER-010** — AC-010, executable check (observes peak and retained bytes from a global counting allocator across all threads while maximum-size requests and responses are encoded): fails an implementation whose encoding buffer grows past the stated reservation, or a measurement that counts only the test thread and misses allocations on runtime worker threads.
- **VER-011** — AC-011, executable check (observes bindings zero-drift and the boundary check at the delivering commit): fails a change that leaves generated bindings stale or `execution/PRODUCT_STRUCTURE.md` pointing at a location that no longer holds MOD-07.
- **VER-012** — AC-012, judgment by the independent reviewer of the delivering pull request: reads the diff against IF-10's and IF-03's `MustHold` in `execution/_Decomposition/DECOMPOSITION.md` §12 and against CLM-001, and runs VER-003 and VER-005 at the reviewed commit themselves, since tool permission boundaries are high-consequence.

## Governing Values and Decisions — Axiology

- **AX-001** — *Every call has a named caller.* Better is every admitted call traceable to exactly one thread's own lease. This is never bought by falling back to a default thread, sharing one lease across threads, or guessing a caller the supplier did not send.
- **AX-002** — *One tool plane, held by the compiler.* Better is less code: one bridge in one crate whose dependency on the core alone is held by Cargo, moved rather than copied. This is never bought by dropping any IF-10 `MustHold` condition.
- **AX-003** — *Measured before bounded.* Better is a memory figure counted across every thread before contained work depends on it. This is never bought by a count that misses threads or by a bound stated without a check that holds it.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-028 OBJ-006 | REQ-001 | AC-001 | VER-001 | `cargo metadata` shows `crates/mcp` on `crates/core` only, and no second `mcp` module |
| OUT-001 | SOW-028 OBJ-006 | REQ-002 | AC-002 | VER-002 | Bridge tests refuse each breach and show no bearer in output or logs |
| OUT-002 | SOW-028 SOW-031 OBJ-006 | REQ-003 | AC-003 | VER-003 | Shared-process admission per thread, refusal of a missing or unknown caller |
| OUT-002 | SOW-028 SOW-031 OBJ-006 | REQ-004 | AC-004 | VER-004 | Session-bound attribution, including an unidentified subagent call |
| OUT-002 | SOW-028 OBJ-006 | REQ-005 | AC-005 | VER-005 | A late body after Stop is refused |
| OUT-002 | SOW-028 OBJ-006 | REQ-006 | AC-006 | VER-006 | Two callers' equal IDs admitted; one caller's repeat on the same tool server refused |
| OUT-003 | SOW-031 OBJ-006 | REQ-007 REQ-008 | AC-007 | VER-007 | Typed caller and project, raw bytes kept, pending future dropped on `close`, independent application work finishes |
| OUT-003 | SOW-029 OBJ-006 | REQ-009 | AC-008 | VER-008 | Two namespaces served; the reserved name refused before start |
| OUT-002 | SOW-028 OBJ-006 | REQ-010 | AC-009 | VER-009 | Admission moves to the new endpoint and the old one admits nothing |
| OUT-004 | SOW-028 OBJ-006 | REQ-011 REQ-012 | AC-010 | VER-010 | Peak encoding bytes within the stated reservation; baseline figure in the pull request |
| OUT-003 | SOW-029 OBJ-006 | REQ-013 | AC-011 | VER-011 | Bindings zero-drift and the boundary check pass |
| OUT-001 | SOW-028 SOW-029 SOW-031 OBJ-006 | REQ-014 CLM-001 | AC-012 | VER-012 | The diff read against IF-10, IF-03 and CLM-001, with the decisive checks rerun |
