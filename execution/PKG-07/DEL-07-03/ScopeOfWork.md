---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-07-03
package_id: PKG-07
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-041, SOW-043, SOW-071, SOW-072, SOW-077, SOW-078, SOW-101, SOW-102, SOW-103]
package_objective_refs: [OBJ-004, OBJ-006, OBJ-008, OBJ-009, OBJ-010]
---

# Scope of Work — DEL-07-03 Conversation Parts by Capability

## Purpose and Objective Traceability

Every harness is an equal citizen: what a person can do in a conversation does
not depend on which harness the thread runs, except where its supplier does
not offer it, and then the interface does not pretend it does
(`docs/PRD.md` §1 Goal 4, §4). A standalone domain application composes the
engine's parts into its own layout rather than being forced into
`StandardLayout` (`docs/PRD.md` §2, §5 scenario 2). This deliverable makes the
conversation parts offer fork, mid-turn steer or queued send by the thread's
declared capabilities, show diffs, subagents and assignments on every harness
as far as the engine exposes them, and work both inside an application's own
layout and inside `StandardLayout`.

It serves SOW-041 and SOW-043 under OBJ-006 and OBJ-008
(`execution/_Decomposition/DECOMPOSITION.md` §4, §8, §14). It lands in
`MOD-05` only.

- **OUT-001** — Conversation parts of `@chirality/engine-ui` (the conversation, composer, `ItemView`, the side panel and its diff, subagent and assignment views) that offer each capability-dependent action by the thread's declared capabilities and show diffs, subagents and assignments on every harness.
- **OUT-002** — Interface tests on engine-produced data, per capability and per harness, showing each action offered or withheld, and showing fork, diffs, subagents and cross-harness assignments.
- **OUT-003** — A consumer check that composes chosen parts from the packed package in an application's own layout, outside `StandardLayout`, beside the existing `StandardLayout` composition.

## Deliverable Definition — Ontology

**Terms.**

- *Capability flag.* What an adapter declares its harness offers (at least `fork`, mid-turn `steer` and supplier settings), carried in the engine's snapshot for each harness (`DECOMPOSITION.md` §2).
- *Capability-dependent action.* Fork at a message (needs `fork`), steer a running turn (needs `steer`), and queued send (offered where `steer` is not declared).
- *Queued send.* A message sent during a running turn on a harness that does not declare `steer`; the engine queues it and delivers it when the turn ends.
- *Subagent view.* A Native Subagent shown under the thread that started it, readable and followed live, and stoppable, showing only what the supplier exposes.
- *Assignment view.* The assign, message, read, report and close relation between two engine threads, shown on both threads, whatever harnesses they run.
- *Composition outside `StandardLayout`.* An application rendering `EngineClient`, store hooks and chosen parts (`ItemView`, approvals and questions, `Harnesses`, the conversation and composer) in a layout of its own, with no `StandardLayout` in the tree.
- *Engine-produced data.* Replay data in `packages/ui/src/testing/engine-data` written by the engine's export from engine runs, never written by hand.

**Boundary.**

- **CLM-001** — Declaring capability flags and the turn-delivery queue belongs to `DEL-02-03`. The harness-neutral operations and state the parts call and read belong to `DEL-02-05`. Fork and subagent projection on Claude Code and Antigravity, and their replay data, belong to `DEL-04-05`. Cross-harness assignment and its replay data belong to `DEL-02-04`. The per-harness engine data comparison (`interface_data`) belongs to `DEL-04-02`. The IPC commands and the generated client belong to `DEL-07-01`. Harness lifecycle in `FirstUse` and `Harnesses` belongs to `DEL-07-02`. An application's own layout, domain and styles belong to that application.
- This deliverable adds no engine capability and fakes none: where the engine does not report something, the parts do not show it.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Each capability-dependent action is offered by the thread's harness's declared capability flags as the engine reports them, and withheld otherwise. No part infers a capability from the harness's name.
- **REQ-002** — On a harness that does not declare `steer`, a message sent during a running turn is offered as a queued send, shown as waiting while the engine holds it, and shown as sent when the engine delivers it after the turn ends. The parts keep no queue of their own.
- **REQ-003** — Where the thread's harness declares `fork`, the person can fork the thread at a message, and the forked thread opens as the engine reports it.
- **REQ-004** — The agent's file changes are shown as diffs the person can review, on every harness whose engine data carries file changes.
- **REQ-005** — Where the engine reports a Native Subagent, it is shown under the thread that started it, can be read and followed live, and can be stopped where the engine offers Stop for it. A subagent the supplier exposes only as one tool call is shown as that tool call.
- **REQ-006** — An assignment between two engine threads is shown on both threads, whichever harnesses they run, and the person can open, message and stop either thread.
- **REQ-007** — `EngineClient`, the store hooks and the parts work inside an application's own layout without `StandardLayout`, and `StandardLayout` composes the same parts. A host may scope parts to independent projects and threads on one store. Without a scope they follow the store's selection. Each mounted thread stays current through resynchronization, and unmounting one view leaves the others live. The host can import the client and state without CSS. The parts' theme applies only within engine regions.
- **REQ-008** — The parts use nothing the engine does not expose: every engine call goes through `EngineClient` with the generated types, and no part reaches the host transport around it.
- **REQ-009** — The interface tests that examine REQ-001 to REQ-006 replay engine-produced data.
- **REQ-010** — This deliverable shall perform no act owned by another deliverable: capability flags and the queue (`DEL-02-03`), the harness-neutral API (`DEL-02-05`), subagent and fork projection on Claude Code and Antigravity (`DEL-04-05`), cross-harness assignment (`DEL-02-04`), the engine data comparison (`DEL-04-02`), the IPC commands and generated client (`DEL-07-01`) and harness lifecycle parts (`DEL-07-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — For each capability (`fork`, `steer`) and each harness's engine data, an interface test shows the dependent action offered when the flag is declared and withheld when it is not, and queued send offered exactly where `steer` is not declared.
- **AC-002** — On engine data from a harness without `steer`, a message sent during a running turn is shown waiting, then shown sent after the turn ends, in the order it was sent.
- **AC-003** — On engine data with `fork` declared, forking at a message opens the forked thread; on engine data with file changes, each change is shown as a diff.
- **AC-004** — On engine data from Codex and Claude Code, subagents are shown under the thread that started them, read and followed as their events arrive, and stoppable where the engine offers it; on Antigravity engine data, a subagent is shown as one tool call.
- **AC-005** — On recorded cross-harness assignment data, the assignment is shown on both threads, and each thread can be opened, messaged and stopped.
- **AC-006** — The consumer check packs the package, composes `EngineClient`, store hooks and chosen parts in its own layout with no `StandardLayout`, and builds. It mounts two thread views under one provider, leaves a styled host button outside every engine region, and builds the state entry without CSS. The packed package holds no tests.
- **AC-007** — `StandardLayout` composes the same parts, and its interface tests pass.
- **AC-008** — No part calls the host transport except through `EngineClient`, and only the generated client names an `engine:` command.
- **AC-009** — The data every test above replays equals what the engine's export produces from the engine's own runs.
- **AC-010** — The delivering diff changes no Module other than `MOD-05` (tests and `packages/ui/scripts` sit outside the product partition) and performs none of the acts REQ-010 excludes.

## Production and Verification Method — Praxeology

**Method choices.**

- The parts read capability flags from the engine's state; a capability test is written once and run for each harness's data.
- The consumer check is extended so that it composes parts outside `StandardLayout`, because a check that composes only `StandardLayout` cannot show that an application's own layout works.
- Replay data comes from the engine's export and is regenerated, never merged by hand.
- No test asserts wording; tests find actions by their role and observe what is offered or withheld.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes, per capability and per harness on replayed engine data, whether fork, steer and queued send are offered; a part that offers an undeclared action, withholds a declared one or decides by harness name fails it.
- **VER-002** — AC-002, executable check: observes a message sent during a running turn on data without `steer` through waiting and delivery; a part that sends it as a steer, drops it, or reorders it fails it.
- **VER-003** — AC-003, executable check: observes the forked thread opening from a message on `fork` data and file changes rendered as diffs; a fork offered without the flag, or a file change not shown as a diff, fails it.
- **VER-004** — AC-004, executable check: observes subagents placed under their parent, updated live and stopped on Codex and Claude Code data, and one tool call on Antigravity data; a subagent shown at top level, or a stop offered the engine does not offer, fails it.
- **VER-005** — AC-005, executable check: observes both threads of a recorded cross-harness assignment and the open, message and stop actions on each; an assignment shown on one thread only fails it.
- **VER-006** — AC-006, executable check: observes `npm run consumer` in `packages/ui` building a clean consumer whose entry composes parts without `StandardLayout`, and rejecting a packed test; a part that only renders inside `StandardLayout`, shared selection across scoped conversations, engine styles reaching the host button or CSS in the state bundle fails it. Store tests exercise simultaneous views through a missed event and unmount.
- **VER-007** — AC-007, executable check: observes the `StandardLayout` interface tests; a part changed so that `StandardLayout` no longer composes it fails them.
- **VER-008** — AC-008, executable check plus judgment by the independent reviewer of the delivering pull request: the boundary check's rule that only the generated client names an `engine:` command (`DEL-01-01/REQ-005`) observes the imports, and the reviewer examines the parts against IF-08's `MustHold` that they use nothing the engine does not expose; a part that calls the transport directly fails either.
- **VER-009** — AC-009, comparison with a named reference: the engine's export (`crates/engine/src/testkit/export.rs`) run by the `interface_data` comparison; replay data that differs from it fails.
- **VER-010** — AC-010, judgment by the independent reviewer of the delivering pull request: reads the diff to confirm it changes no Module other than `MOD-05` (with tests and `packages/ui/scripts` permitted under outside roots) and reads it against CLM-001 for any act REQ-010 excludes.

## Governing Values and Decisions — Axiology

- **AX-001** — *Equal harnesses.* Better is fewer places where a part treats one harness differently from another; the target is none beyond its declared capabilities and what its engine data carries. This is never bought by offering an action the supplier does not offer.
- **AX-002** — *Composable parts.* Better is more of the package usable in an application's own layout without `StandardLayout`. This is never bought by a part reaching around `EngineClient` or using anything the engine does not expose.
- **AX-003** — *Subtraction.* Better is less interface code deciding what a harness can do; the declared flags already say it, so the parts read them rather than keep per-harness rules. This is never bought by dropping an action a declared capability offers.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-043 OBJ-008 | REQ-001 REQ-003 | AC-001 | VER-001 | Per capability and per harness, actions offered exactly where declared |
| OUT-001 | SOW-043 OBJ-008 | REQ-002 | AC-002 | VER-002 | A queued send shown waiting, then sent in order after the turn |
| OUT-002 | SOW-043 OBJ-008 | REQ-003 REQ-004 | AC-003 | VER-003 | Fork opens the forked thread; file changes render as diffs |
| OUT-002 | SOW-043 OBJ-008 | REQ-005 | AC-004 | VER-004 | Subagents under their parent on Codex and Claude Code; one tool call on Antigravity |
| OUT-002 | SOW-041 OBJ-008 | REQ-006 | AC-005 | VER-005 | Cross-harness assignment shown and actionable on both threads |
| OUT-003 | SOW-041 OBJ-006 | REQ-007 | AC-006 | VER-006 | `npm run consumer` builds a consumer that composes parts outside `StandardLayout` |
| OUT-001 | SOW-041 OBJ-006 | REQ-007 | AC-007 | VER-007 | `StandardLayout` tests pass |
| OUT-001 | SOW-041 OBJ-006 | REQ-008 | AC-008 | VER-008 | The boundary check's result and the reviewer's reading against IF-08 `MustHold` |
| OUT-002 | SOW-041 SOW-043 OBJ-006 OBJ-008 | REQ-009 | AC-009 | VER-009 | The `interface_data` comparison passes for the data these tests replay |
| OUT-001 | SOW-041 SOW-043 OBJ-006 OBJ-008 | REQ-010 CLM-001 | AC-010 | VER-010 | The delivering diff, read against CLM-001 |
