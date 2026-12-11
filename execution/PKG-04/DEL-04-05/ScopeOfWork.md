---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-05
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-037, SOW-043]
package_objective_refs: [OBJ-004, OBJ-008]
---

# Scope of Work — DEL-04-05 Subagent Visibility and Fork on Claude Code and Antigravity

## Purpose and Objective Traceability

On Codex a person sees the agent's subagents under the thread that started
them, follows them live, reads them and stops them, and can fork a thread at
a message to try an alternative. On Claude Code and Antigravity none of this
is shown today, though Claude Code puts its subagents on the wire as
structured frames and offers a session fork. This deliverable gives Claude
Code threads what their supplier really offers, each part verified against
the real runtime before the engine claims it, and shows Antigravity's
subagent as the single tool call its supplier exposes, inventing nothing
beyond it. A person then gets as much on each harness as its supplier allows,
and no more than it allows.

It serves SOW-037 under OBJ-004 and OBJ-008, and SOW-043 under OBJ-008
(`execution/_Decomposition/DECOMPOSITION.md` §1 S2, §3 Assignment and
subagents, §4, §8 phase 4, §14).

- **OUT-001** — Claude Code subagent projection: task frames (`system/task_started`, `system/background_tasks_changed`, `system/task_updated`, `system/task_notification`) and nested frames carrying `parent_tool_use_id` become subagent items under the thread that started them, read, followed live and stoppable.
- **OUT-002** — Claude Code fork at a message, through the supplier's own session fork, giving a new thread on Claude Code with the conversation up to that message.
- **OUT-003** — Antigravity's `invoke_subagent` shown as the one tool call its supplier exposes (`tool_call` in progress, then `tool_call_update` completed), and what Antigravity sends on the parent's session shown as that session's, with no synthesized subagent item or child session.
- **OUT-004** — Recorded frames and replay data at the Tested Versions (Claude Code `2.1.337`, Antigravity `1.5.22`) for each behaviour above: fork as a conformance scenario file, the subagent cases as recordings their own drivers replay, each exported by `interface_data`.

## Deliverable Definition — Ontology

**Terms.**

- *Subagent item.* An item in the parent thread representing one native subagent: its task, its status, its output as the supplier streams it, and its result. It is not an engine thread.
- *Read.* Showing a subagent's content beyond its status: what it has sent so far and its result, as the supplier exposes them.
- *Followed live.* The subagent item updates as the supplier's frames arrive during the parent's turn.
- *Stop.* Ending one running subagent without ending its parent's turn, through a control the supplier offers.
- *Fork at a message.* Starting a new thread whose conversation is the source thread's up to a chosen message, leaving the source unchanged.
- *Verified directly.* Shown to work by a live run of the unmodified runtime at its Tested Version against a local stub model with a scratch profile, recorded as frames, before the adapter declares or offers it.

**Boundary.**

- **CLM-001** — Capability flags, by which the adapter declares `fork` and subagent controls, are `DEL-02-03`'s. Recording the routing index entry for an engine-created fork is `DEL-02-02`'s. Refusing a nested `assign` from a subagent is `DEL-02-04`'s. Attributing a subagent's tool call to its caller at the tool plane is `DEL-05-01`'s. The conformance runner and its frame replay are `DEL-04-02`'s. Codex subagents and fork, carried by the Codex adapter, are `DEL-04-03`'s. Showing subagents, fork and diffs in the interface parts is `DEL-07-03`'s. Contained mode on these harnesses is `DEL-06-02`'s. Three extensions of those parts are this deliverable's, approved by the integrator (PR #77): where an unsent Claude Code fork was forked (`ForkPoint`, a thread and a message id) kept in `DEL-02-02`'s routing index, since Claude Code keeps a fork only once it is sent a message; the `forks` and `source` steps in `DEL-04-02`'s conformance runner, which `fork.json` needs; and the native subagent item and `stop_subagent` on `IF-03`, `IF-13` and `IF-07` (`crates/tauri`, `packages/ui/src/engine`; no interface part).
- **CLM-002** — Where direct verification shows that Claude Code does not offer one of fork at a message, a subagent's read or a subagent's Stop, that action is not declared or offered, and the gap is reported to the owner. Nothing the supplier does not expose is synthesized.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The Claude Code adapter turns task frames and nested frames carrying `parent_tool_use_id` into subagent items under the thread whose turn started them, updated live as frames arrive.
- **REQ-002** — A Claude Code subagent's read and Stop are each verified directly before the adapter offers them, and Stop ends that subagent only, leaving the parent's turn running.
- **REQ-003** — Claude Code fork at a message is verified directly before the adapter declares `fork`; a fork gives a new Claude Code thread with its own native session whose conversation is the source's up to the chosen message, and leaves the source unchanged.
- **REQ-004** — The Antigravity adapter shows `invoke_subagent` as one tool call item with the supplier's own status and result, and declares no subagent read or Stop and no `fork` it has not verified.
- **REQ-005** — No adapter emits a subagent item, child thread, nested event or capability that its supplier's frames do not carry (`PRD/REQ-011`).
- **REQ-006** — Each behaviour has recorded frames at its harness's Tested Version and replay data written by the engine's export, both checked in pull requests by replay and by the `interface_data` comparison.
- **REQ-007** — This deliverable shall perform no act owned by another deliverable: capability flags (`DEL-02-03`), the routing index (`DEL-02-02`), nested `assign` refusal (`DEL-02-04`), tool-plane attribution (`DEL-05-01`), the conformance runner (`DEL-04-02`), Codex subagents and fork (`DEL-04-03`), the interface parts (`DEL-07-03`) and contained mode (`DEL-06-02`) are each cited to its owner in CLM-001, save the three extensions CLM-001 names as this deliverable's.

### Acceptance criteria

- **AC-001** — In replay of frames recorded from Claude Code `2.1.337`, a subagent's task frames and nested frames become one subagent item under the parent thread, updated as each frame arrives.
- **AC-002** — A live run on Claude Code `2.1.337` shows directly that fork at a message gives a new thread with the conversation up to that message and leaves the source unchanged; its frames are recorded and replay.
- **AC-003** — A live run on Claude Code `2.1.337` shows directly that a subagent's content and result can be read while and after it runs; its frames are recorded and replay.
- **AC-004** — A live run on Claude Code `2.1.337` shows directly that one subagent stops while its parent's turn continues; its frames are recorded and replay.
- **AC-005** — In replay of frames recorded from Antigravity `1.5.22`, `invoke_subagent` appears as one tool call item; what Antigravity sends on the parent's session is shown as that session's, and no synthesized subagent item or child thread is produced.
- **AC-006** — `interface_data` passes with replay data for each behaviour above, and fails when the committed data differs from what the adapters produce.
- **AC-007** — Each harness declares only actions verified directly at its Tested Version; any of fork, read or Stop that verification did not show is undeclared and reported to the owner.
- **AC-008** — The delivering diff makes no change owned by another deliverable in CLM-001 beyond the three extensions CLM-001 names as this deliverable's.

## Production and Verification Method — Praxeology

**Method choices.**

- Project only what the supplier sends; the adapter adds structure from frame fields (`parent_tool_use_id`, task identifiers) and adds no content.
- Fork through the supplier's own session fork, so the supplier keeps the conversation and the engine stores none.
- Each behaviour is recorded and replays in every pull request: fork as a scenario file in the conformance suite on every harness, through two runner steps (`forks`, `source`) added to it; Claude Code's subagent cases and Antigravity's, each a recording its own driver replays (`testkit/claude_subagents.rs`, `testkit/native_subagents.rs`), whose interface data `interface_data` writes and checks.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes the items the Claude Code adapter emits from recorded task and nested frames; a nested frame shown at the parent's top level, or a subagent attached to the wrong thread, fails.
- **VER-002** — AC-002, executable check: observes, in a live run and its replay, the forked thread's conversation and the source's after the fork; a fork that copies the whole session or alters the source fails.
- **VER-003** — AC-003, executable check: observes, in a live run and its replay, the subagent's content and result read during and after its run; a read that returns only status, or text the supplier did not send, fails.
- **VER-004** — AC-004, executable check: observes, in a live run and its replay, the stopped subagent's end and the parent turn's continuation; a Stop that ends the parent's turn fails.
- **VER-005** — AC-005, executable check: observes the items the Antigravity adapter emits from recorded `invoke_subagent` frames and what follows on the parent's session; a second item for the call, a synthesized subagent item or a child thread fails.
- **VER-006** — AC-006, executable check: observes `interface_data` on current data and on a scratch copy with one adapter's output altered; stale replay data fails.
- **VER-007** — AC-007, judgment by the independent reviewer: reads each harness's declared actions against the recorded live runs, running them at the reviewed commit; a declared action with no direct verification fails.
- **VER-008** — AC-008, judgment by the independent reviewer: reads the diff against CLM-001; a change to the capability flag mechanism or to the interface parts, or to another deliverable's part beyond the three named extensions, fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *As much as the supplier offers.* Better is more of a supplier's real subagent and fork behaviour available to the person; the target is all it exposes. This is never bought by an item, event or action the supplier does not carry.
- **AX-002** — *Claimed only when shown.* Better is a declaration backed by a recorded live run. This is never bought by declaring an action from documentation or inference alone.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-037 OBJ-004 OBJ-008 | REQ-001 REQ-005 | AC-001 | VER-001 | Subagent items from recorded Claude Code task frames |
| OUT-002 | SOW-043 OBJ-008 | REQ-003 | AC-002 | VER-002 | Live fork run recorded and replayed |
| OUT-001 | SOW-037 OBJ-004 OBJ-008 | REQ-002 | AC-003 | VER-003 | Live subagent read recorded and replayed |
| OUT-001 | SOW-037 OBJ-004 OBJ-008 | REQ-002 | AC-004 | VER-004 | Live subagent Stop recorded and replayed |
| OUT-003 | SOW-037 OBJ-004 OBJ-008 | REQ-004 REQ-005 | AC-005 | VER-005 | One tool call item from recorded Antigravity frames; the parent session's own as its own |
| OUT-004 | SOW-037 SOW-043 OBJ-004 OBJ-008 | REQ-006 | AC-006 | VER-006 | `interface_data` pass on current data and fail on altered output |
| OUT-004 | SOW-037 SOW-043 OBJ-004 OBJ-008 | REQ-002 REQ-003 REQ-004 CLM-002 | AC-007 | VER-007 | Declared actions paired with recorded live runs |
| OUT-004 | SOW-037 SOW-043 OBJ-004 OBJ-008 | REQ-007 CLM-001 | AC-008 | VER-008 | The diff read against CLM-001 |
