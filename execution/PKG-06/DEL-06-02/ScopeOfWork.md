---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-06-02
package_id: PKG-06
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-030, SOW-038, SOW-095, SOW-096, SOW-097, SOW-098, SOW-099, SOW-100, SOW-147]
package_objective_refs: [OBJ-006, OBJ-007]
---

# Scope of Work — DEL-06-02 Contained Mode on Claude Code and Antigravity

## Purpose and Objective Traceability

A contained host should be able to choose any harness and get the same
strict session. This deliverable runs Claude Code and Antigravity under the
contained contract (IF-14) with each supplier restricted as far as it allows,
states in IF-14 what each supplier still offers or keeps after that
restriction, and shows that the same contained scenario holds on all three
harnesses.

It serves SOW-030 and SOW-038 under OBJ-006 and OBJ-007
(`execution/_Decomposition/DECOMPOSITION.md` §8, §13 and §14). It carries
OBJ-007's check of §5 scenario 3 on each harness.

- **OUT-001** — Claude Code contained mode under IF-14.
- **OUT-002** — Antigravity contained mode under IF-14.
- **OUT-003** — The per-harness guarantees for Claude Code and Antigravity in IF-14.
- **OUT-004** — The contained scenarios on Claude Code and Antigravity, with their recorded frames replayed in pull requests.

## Deliverable Definition — Ontology

**Terms.**

- *Contained session, catalog, unavoidable built-in, `TerminationCause`, memory bound, frame transport.* As IF-14 defines them.
- *Claude Code restriction.* At Claude Code `2.1.337`, `--restricted --tools "" --strict-mcp-config` with only the contained bridge configured, under which the offered tools match the catalog exactly.
- *Antigravity restriction.* At Antigravity `1.5.22`, a restricted named agent (`tools: []`, with only the contained bridge in `mcpServers`). It still offers `call_mcp_tool`, `list_resources`, `read_resource` and `manage_task`, and no file, shell or web tool.
- *Catalog call on Antigravity.* `call_mcp_tool` naming a catalog tool. `call_mcp_tool` naming anything else, and an invocation of `list_resources`, `read_resource` or `manage_task`, are outside the catalog.
- *Per-harness guarantee.* A supplier fact at its Tested Version that IF-14 states for hosts, such as the permissions on Antigravity’s live-session database and whether the restricted agent retains the bridge registration.
- *The contained scenario.* §5 scenario 3: a session on a harness launched as the host requires, run against the host's catalog, that ends on any activity outside the catalog with one cause the host reads after close, within the memory reserved at start.

**Boundary.**

- **CLM-001** — IF-14 itself, Codex contained mode, the ported memory checks and the removal of the separate Codex engine are `DEL-06-01`'s. The bridge's leases and attribution are `DEL-05-01`'s. Subagent visibility and fork on the standard Claude Code and Antigravity adapters are `DEL-04-05`'s. The host's own OS sandbox, model relay, session admission and domain authorization are the contained host's.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Claude Code runs contained under IF-14 with the Claude Code restriction, so the tools it offers are exactly the catalog, and with IF-14's catalog policy, typed refusals, item classes and `TerminationCause`.
- **REQ-002** — Antigravity runs contained under IF-14 with the Antigravity restriction. A catalog call is admitted; any activity outside the catalog, including an invocation of each remaining built-in, ends the session with a typed cause.
- **REQ-003** — IF-14 states the per-harness guarantees of Claude Code and Antigravity at their Tested Versions, including the tools each offers after restriction and Antigravity's `0o600` live-session database, and they are re-examined whenever a Tested Version moves.
- **REQ-004** — The bridge header Antigravity keeps in its live-session database grants no authority once the contained session is closed.
- **REQ-005** — On both harnesses memory is reserved at start and never grown, within the bound IF-14 computes, and the ported counting-allocator checks, written against IF-14, run on each.
- **REQ-006** — No external MCP server reaches a contained session on either harness.
- **REQ-007** — The contained scenario passes on Claude Code and Antigravity as on Codex, on recorded frames in pull requests and on the real runtimes locally and at release.
- **REQ-008** — The open holds `DEL-06-01/TBD-001` to `DEL-06-01/TBD-004` stay open here: this deliverable adds no engine-side frame prescan, in-sandbox tool endpoint, tool-offer inspection or launch-proof requirement for either harness.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: IF-14, Codex contained mode, the ported memory checks and the removal of the separate engine (`DEL-06-01`), the bridge's leases and attribution (`DEL-05-01`), and standard-adapter subagent visibility and fork (`DEL-04-05`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — On Claude Code, a contained session ends with the expected cause when an out-of-catalog tool is called and when a bridge refusal occurs; a host cause of higher rank raised afterwards still wins; and the cause is readable after close.
- **AC-002** — On Antigravity, a catalog call through `call_mcp_tool` is admitted, and the session ends with the expected cause when `call_mcp_tool` names a tool outside the catalog, when each of `list_resources`, `read_resource` and `manage_task` is invoked, and when a bridge refusal occurs; a later host cause of higher rank still wins; and the cause is readable after close.
- **AC-003** — The tools each harness offers its model in a contained session at its Tested Version agree with IF-14's per-harness guarantees.
- **AC-004** — After an Antigravity contained session closes, its issued bridge header grants no authority at the closed endpoint or any live bridge endpoint. Any copy found in the session database must also be refused. If no copy is found, the check must show what it inspected and establish absence.
- **AC-005** — The ported counting-allocator checks pass on Claude Code and Antigravity contained sessions: session-owned reservations recorded at the end of startup show zero subsequent capacity growth across worker threads, peak counted bytes stay within IF-14's computed bound, memory exhaustion latches the typed memory-exhaustion `TerminationCause`, and nothing remains allocated after final drop.
- **AC-006** — The supplier configuration of a contained session on either harness names only the contained bridge.
- **AC-007** — The contained scenario passes on Codex, Claude Code and Antigravity, and the recorded frames of each replay in pull requests.
- **AC-008** — The change adds nothing that decides `DEL-06-01/TBD-001` to `DEL-06-01/TBD-004`.
- **AC-009** — An independent reviewer finds the change meets IF-10's and IF-14's `MustHold`, and performs no act CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- Each harness's contained mode lives in its own adapter lane and reuses `crates/adapters/src/contained/`, adding no second policy or latch.
- The same scenario files run on all three harnesses; a harness differs only in the per-harness guarantees IF-14 states.
- Recorded frames are captured at each Tested Version against a local stub model with scratch profiles.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (observes the latched cause for each trigger on recorded Claude Code `2.1.337` frames, then after a later host cause, then after close): fails an implementation that lets a non-catalog call run, loses a bridge refusal, or lets a lower cause replace a higher one.
- **VER-002** — AC-002, executable check (observes admission of a catalog call and the latched cause for each out-of-catalog trigger on recorded Antigravity `1.5.22` frames): fails an implementation that treats `call_mcp_tool` as always in the catalog, or lets a remaining built-in run.
- **VER-003** — AC-003, comparison with a named reference: IF-14's per-harness guarantees against the tool offers each restricted runtime sends to a loopback stub model at its Tested Version; fails a guarantee that omits an offered tool or an adapter whose restriction offers more than IF-14 states.
- **VER-004** — AC-004, executable check. At the Tested Version, inspect the restricted session’s private scratch database and any write-ahead log at turn completion and after close. Record the bytes inspected and whether the issued bearer was found, without logging its value. Missing or unreadable evidence fails the check. Always test the issued header after close, and test any saved copy too. The old endpoint must be closed, and every live endpoint in the test, including a concurrent session and a later one, must reject the old header while accepting its own.
- **VER-005** — AC-005, executable check (records session-owned reservations at the end of startup and observes post-startup capacity growth, peak and retained bytes from a global counting allocator across every thread against IF-14's computed bound, and the latched memory-exhaustion `TerminationCause`, for each harness): fails an implementation whose adapter lazily allocates a channel or grows a buffer after startup even below the aggregate bound, buffers a supplier frame or event outside the reservation, fails to latch the typed memory-exhaustion cause, or leaks after drop.
- **VER-006** — AC-006, executable check (observes the MCP configuration each harness is launched with in a contained session): fails an implementation that passes an application's external server or any second server into a contained session.
- **VER-007** — AC-007, executable check (observes the contained scenario's outcome on each harness's recorded frames in pull requests and on each real runtime locally): fails an implementation where any harness misses the catalog policy, the cause, or the memory bound.
- **VER-008** — AC-008, judgment by the independent reviewer of the delivering pull request: reads the diff for any engine-side frame prescan, in-sandbox endpoint, tool-offer inspection, or launch-proof requirement.
- **VER-009** — AC-009, judgment by the independent reviewer of the delivering pull request: reads the diff against IF-10 and IF-14 `MustHold` in `execution/_Decomposition/DECOMPOSITION.md` §12 and against CLM-001, and runs VER-002 and VER-005 at the reviewed commit themselves, since tool permission boundaries and embedded memory bounds are high-consequence.

## Governing Values and Decisions — Axiology

- **AX-001** — *Harnesses are equal under containment.* Better is the same scenario passing on every harness with differences only where IF-14 states a supplier fact. This is never bought by hiding a built-in a supplier still offers; it is stated and ends the session when invoked.
- **AX-002** — *One policy.* Better is less code: one catalog policy and one latch shared by every adapter. This is never bought by a weaker policy on a harness whose restriction is less complete.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-038 OBJ-007 | REQ-001 | AC-001 | VER-001 | The expected cause for each trigger on Claude Code; a later higher host cause wins |
| OUT-002 | SOW-038 OBJ-007 | REQ-002 | AC-002 | VER-002 | Catalog call admitted; each built-in and non-catalog call ends the Antigravity session |
| OUT-003 | SOW-038 OBJ-007 | REQ-003 | AC-003 | VER-003 | Recorded offers agree with IF-14's guarantees |
| OUT-003 | SOW-038 OBJ-007 | REQ-004 | AC-004 | VER-004 | The issued header and any saved copy are refused after close, with evidence if absent |
| OUT-004 | SOW-038 OBJ-007 | REQ-005 | AC-005 | VER-005 | Startup reservation fixed with zero post-startup capacity growth, peak within bound, memory-exhaustion cause latched on both harnesses |
| OUT-004 | SOW-030 OBJ-006 | REQ-006 | AC-006 | VER-006 | Only the contained bridge in each contained session's configuration |
| OUT-004 | SOW-038 OBJ-007 | REQ-007 | AC-007 | VER-007 | §5 scenario 3 on all three harnesses |
| OUT-003 | SOW-038 OBJ-007 | REQ-008 | AC-008 | VER-008 | Nothing in the diff decides an open hold |
| OUT-001 | SOW-030 SOW-038 OBJ-006 OBJ-007 | REQ-009 CLM-001 | AC-009 | VER-009 | The diff read against IF-10, IF-14 and CLM-001, with the decisive checks rerun |
