---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-06-01
package_id: PKG-06
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-027, SOW-030, SOW-038, SOW-039, SOW-095, SOW-096, SOW-097, SOW-098, SOW-099, SOW-100, SOW-102, SOW-147]
package_objective_refs: [OBJ-006, OBJ-007, OBJ-010]
---

# Scope of Work — DEL-06-01 Contained Mode Contract and Codex Contained Mode

## Purpose and Objective Traceability

A contained host needs a session it can bound: only its catalog, memory
reserved up front and never grown, and one terminal cause it can read after
close. This deliverable defines the contained contract (IF-14) once, on the
same types, ports, launch seam, tool plane and adapters every standard session
uses, and runs Codex under it. It proves the memory bound with the
counting-allocator checks the separate Codex-only contained engine passes,
then deletes that engine and IF-02 in the same change, so the product keeps
one implementation.

It serves SOW-027, SOW-030, SOW-038 and SOW-039 under OBJ-006 and OBJ-007
(`execution/_Decomposition/DECOMPOSITION.md` §8, §11, §13 and §14).
`DEL-06-02` brings Claude Code and Antigravity under the same contract.

- **OUT-001** — IF-14 in MOD-09 (`crates/adapters/src/contained/`): limits, a computable memory bound, the catalog policy, typed refusals and item classes, `TerminationCause`, and a per-harness guarantees section, replacing IF-02.
- **OUT-002** — Codex contained mode over the host's launch and frame transport.
- **OUT-003** — The ported memory checks: `crates/embedded/tests/embedded_memory.rs` and its companions, run on the shared stack with a global counting allocator across threads through exhaustion, close and final drop.
- **OUT-004** — Bridge refusal reporting to the one `TerminationCause` owner (MOD-07).
- **OUT-005** — Removal of the Codex contained engine in `crates/embedded`, IF-02 and the last use of `dynamicTools`, with `docs/embedding.md` replaced by IF-14's account.

## Deliverable Definition — Ontology

**Terms.**

- *Contained session.* A session under IF-14: the host's catalog only, bounded memory, typed refusals and item classes, and one `TerminationCause`. It is a mode of an adapter, not a separate engine.
- *Shared stack.* The core types of MOD-02, IF-01 (`Anchor` and the launcher seam), IF-10 (`mcp::Bridge`) and the adapters in MOD-09. A contained session keeps its own `Store`-free bounded event ring in place of IF-13's `EventSink` and `Gate`, which hold the desktop `Store`.
- *Desktop parts bypassed.* The core's `Store`, the snapshot, numbered events and the `chirality` namespace. A contained session uses none of them.
- *Catalog.* The tools the host gives the session. Anything outside it, including an unavoidable supplier built-in when it is invoked, ends the session.
- *Unavoidable built-in.* A tool the supplier still offers after every restriction. On Codex `0.174.0` with features disabled: the three MCP-resource stubs `list_mcp_resources`, `list_mcp_resource_templates` and `read_mcp_resource`, which `mcp::Bridge` refuses with `-32601`. `request_user_input` is not offered once `[tools.experimental_request_user_input] enabled = false`.
- *`TerminationCause`.* The one terminal cause, latched once, replaced only by a cause of higher rank in a fixed precedence in which the host's own cause ranks highest, and readable after close for as long as the handle lives.
- *Memory bound.* The bytes a contained session may hold, computable from its limits before it starts, reserved at start and never grown; channels, the event sink and MCP encoding buffers count in it.
- *Frame transport.* The host-supplied byte transport to and from the supplier, through `MOD-09`'s frame transport seam (established by `DEL-03-03`; `IF-01` supplies verified launch), on which the host can see each raw frame before the engine parses it.

**Boundary.**

- **CLM-001** — Contained mode on Claude Code and Antigravity is `DEL-06-02`'s. The host launch wrapper is `DEL-03-04`'s. `Anchor`, the launcher seam, the supervisor and the frame transport seam are `DEL-03-03`'s. Per-caller leases and attribution in the bridge are `DEL-05-01`'s, and Codex's standard-session MCP wiring is `DEL-05-02`'s. The host's own OS sandbox, model relay, session admission and domain authorization are the contained host's.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — IF-14 is defined in `crates/adapters/src/contained/` and states the limits, the memory bound as a function of them, the catalog policy, the typed refusals and item classes, `TerminationCause` with its precedence, and each harness's guarantees, with Codex's unavoidable built-ins listed.
- **REQ-002** — A contained session runs on the shared stack and bypasses the desktop parts: a host that uses only IF-14 builds without `crates/install` and `crates/engine`, constructs no `Store`, and is offered no `chirality` tool.
- **REQ-003** — Codex runs contained over the host's launch and frame transport, and the frame transport hands the host each raw frame before the engine parses it.
- **REQ-004** — A call the supplier puts on the wire outside the catalog, an invoked unavoidable built-in and a bridge refusal each end the session with a typed cause, and a bridge refusal reaches the one `TerminationCause` owner.
- **REQ-005** — The cause is latched once and replaced only by a higher one; a host cause of higher rank still wins when it arrives after another cause; and the cause stays readable after close.
- **REQ-006** — Memory is reserved at start and never grown, channels, the event sink and MCP encoding buffers count in it, and exhausting it ends the session through `TerminationCause`.
- **REQ-007** — The memory checks of `crates/embedded/tests` are ported to the shared stack, counting allocations on every thread through exhaustion, close and final drop, and every scenario of the original checks has a ported counterpart or a stated reason in IF-14 why it no longer applies.
- **REQ-008** — No external MCP server reaches a contained session, and no contained session uses `dynamicTools`.
- **REQ-009** — Until the ported checks pass on the shared stack, `crates/embedded/tests` pass unchanged. Then, in the same change, the Codex contained engine, IF-02 and the `crates/embedded` workspace member are removed, `docs/embedding.md` is replaced by IF-14's account, and `execution/PRODUCT_STRUCTURE.md` is corrected for MOD-01, MOD-09, IF-02 and IF-14.
- **REQ-010** — This deliverable decides none of TBD-001 to TBD-004: it adds no engine-side frame prescan, no tool endpoint inside a host sandbox, no inspection of tool offers, and no requirement on how the host proves its launch beyond what IF-01 already states.
- **REQ-011** — This deliverable shall perform no act owned by another deliverable: Claude Code and Antigravity contained mode (`DEL-06-02`), the host launch wrapper (`DEL-03-04`), `Anchor`, the launcher seam, the supervisor and the frame transport seam (`DEL-03-03`), per-caller leases and attribution (`DEL-05-01`), and Codex standard-session MCP wiring (`DEL-05-02`) are each cited to its owner in CLM-001.

**Open.** Each awaits the contained host's own choices (`G2-09`).

- **TBD-001** — Whether the engine scans each whole raw frame lexically (size, UTF-8, duplicate keys, precision-losing numbers) before parsing it in a contained session, or the host keeps that check (SOW-063).
- **TBD-002** — Whether contained sessions support a tool endpoint reachable inside a host's deny-by-default sandbox with the bearer passed by the host, or the host keeps that (SOW-064).
- **TBD-003** — Whether the engine has any part in inspecting the tool offers a harness sends to its model, or that stays with the host (SOW-065).
- **TBD-004** — Whether IF-14 requires a sealed `Anchor` launch as proof of digest-verified launch, or accepts the host's own transport with the host answering for its launch.

### Acceptance criteria

- **AC-001** — The ported memory checks pass on the shared stack: session-owned reservations are recorded at the end of startup and show zero subsequent capacity growth across worker threads during calls, peak counted bytes across every thread stay within the bound IF-14 computes, memory exhaustion latches the typed memory-exhaustion `TerminationCause`, and nothing the session allocated remains after final drop.
- **AC-002** — On Codex, a contained session ends with the expected cause when Codex puts a call outside the catalog on the wire, when a bridge refusal occurs, and when a resource stub is invoked; in each case a host cause of higher rank raised afterwards still wins, and the cause is readable after close.
- **AC-003** — A test host using only IF-14 builds with neither `crates/install` nor `crates/engine` in its dependency graph, runs a Codex contained session with no `Store` constructed, is offered no `chirality` tool, and emits no numbered event.
- **AC-004** — The `thread/start` a Codex contained session sends names only the contained bridge in `config.mcp_servers` and carries no `dynamicTools`.
- **AC-005** — Each scenario of `crates/embedded/tests` at the base commit maps to a ported case or to a stated reason in IF-14.
- **AC-006** — At the delivering commit, `crates/embedded` is gone, IF-02 is gone from the API and from `execution/PRODUCT_STRUCTURE.md`, IF-14 is registered, no product code uses `dynamicTools`, and the boundary check passes.
- **AC-007** — The change adds nothing that decides TBD-001 to TBD-004.
- **AC-008** — An independent reviewer finds the change meets IF-01's, IF-10's and IF-14's `MustHold`, and performs no act CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The latch, its precedence and the two read methods carry over from the separate engine as one small module, not a new design.
- The ported checks are written against IF-14, not against Codex internals, so `DEL-06-02` runs the same checks on its harnesses.
- The removal lands in the same change as its replacement; nothing is kept beside IF-14 as a deprecated form.
- Pull requests replay recorded Codex frames; real-runtime runs against a local stub model with a scratch Codex home are local and at release.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (records session-owned reservations at the end of startup and observes post-startup capacity growth, peak and retained bytes from a `#[global_allocator]` counting every thread against the bound IF-14 computes from the test's limits, and the latched memory-exhaustion `TerminationCause` through exhaustion, close and final drop): fails an implementation that lazily allocates a channel or grows a buffer after startup even below the aggregate bound, grows a channel, sink or encoding buffer past its reservation, fails to latch the typed memory-exhaustion cause, leaks after drop, or counts only the calling thread and misses runtime worker and listener threads.
- **VER-002** — AC-002, executable check (observes the latched cause for each trigger on recorded Codex `0.174.0` frames, a call outside the catalog on the wire, a bridge refusal and each resource stub, then after a later host cause, then after close): fails an implementation that answers a built-in or a refused call and continues, lets a lower cause replace a higher one, or loses the cause at close.
- **VER-003** — AC-003, executable check (observes the test host's dependency graph from `cargo metadata`, that the session runs without a `Store`, and the offered tool list and emitted events): fails an implementation that routes contained events through the core's `Store` or numbering, or that needs the assembly or install crate to build.
- **VER-004** — AC-004, executable check (observes the recorded contained `thread/start` frame's `config.mcp_servers` and `dynamicTools`): fails an implementation that carries an application's external server or a dynamic tool into a contained session.
- **VER-005** — AC-005, comparison with a named reference: the test scenarios in `crates/embedded/tests` (`embedded_memory.rs`, `memory/`, `limits_props.rs`, `embedded_recorded.rs`) at the delivering pull request's base commit, each matched to a ported case or an IF-14 reason; fails a port that silently drops a scenario.
- **VER-006** — AC-006, executable check (observes the source tree, workspace members, a search for `dynamicTools` in product code, and the boundary check): fails a change that leaves the old engine, IF-02 or a `dynamicTools` path in place, or a structure file that disagrees with the tree.
- **VER-007** — AC-007, judgment by the independent reviewer of the delivering pull request: reads the diff for any engine-side frame prescan, in-sandbox endpoint, tool-offer inspection, or launch-proof requirement beyond IF-01.
- **VER-008** — AC-008, judgment by the independent reviewer of the delivering pull request: reads the diff against IF-01, IF-10 and IF-14 `MustHold` in `execution/_Decomposition/DECOMPOSITION.md` §12 and against CLM-001, and runs VER-001 and VER-002 at the reviewed commit themselves, since embedded memory bounds and tool permission boundaries are high-consequence.

## Governing Values and Decisions — Axiology

- **AX-001** — *One implementation.* Better is less code: one contained mode on the shared stack and the separate Codex engine deleted. This is never bought by losing a scenario the separate engine's checks cover, or by weakening the memory bound to fit the shared stack.
- **AX-002** — *The bound is proved, not asserted.* Better is a memory bound computed before start and held by a check that counts every thread. This is never bought by a thread-local count or by excluding a buffer from the bound.
- **AX-003** — *The host's choices stay the host's.* Better is a contract that leaves room for the contained host's open choices. This is never bought by building one answer to TBD-001 to TBD-004 ahead of that host's decision.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-003 | SOW-038 OBJ-007 | REQ-006 REQ-007 | AC-001 | VER-001 | Startup reservation fixed with zero post-startup capacity growth, peak within bound, memory-exhaustion cause latched, zero retained after drop |
| OUT-002 | SOW-038 OBJ-007 | REQ-003 REQ-004 REQ-005 | AC-002 | VER-002 | The expected cause for each trigger; a later higher host cause wins; readable after close |
| OUT-004 | SOW-038 OBJ-007 | REQ-004 | AC-002 | VER-002 | A bridge refusal reaches the one cause owner |
| OUT-001 | SOW-039 OBJ-007 | REQ-001 REQ-002 | AC-003 | VER-003 | A host on IF-14 alone builds without install or assembly and runs with no `Store` |
| OUT-002 | SOW-027 SOW-030 OBJ-006 | REQ-008 | AC-004 | VER-004 | Only the contained bridge in `config.mcp_servers`; no `dynamicTools` |
| OUT-003 | SOW-038 SOW-039 OBJ-007 | REQ-007 | AC-005 | VER-005 | Every original scenario accounted for |
| OUT-005 | SOW-027 SOW-039 OBJ-007 | REQ-009 | AC-006 | VER-006 | No Codex engine, IF-02 or `dynamicTools` left; structure file matches the tree |
| OUT-001 | SOW-038 OBJ-007 | REQ-010 TBD-001 TBD-002 TBD-003 TBD-004 | AC-007 | VER-007 | Nothing in the diff decides an open hold |
| OUT-001 | SOW-038 SOW-039 OBJ-006 OBJ-007 | REQ-011 CLM-001 | AC-008 | VER-008 | The diff read against IF-01, IF-10, IF-14 and CLM-001, with the decisive checks rerun |
