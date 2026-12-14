---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-03
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-016, SOW-017, SOW-075]
package_objective_refs: [OBJ-004, OBJ-008]
---

# Scope of Work — DEL-02-03 Capability Flags and Shared Turn-Delivery Queue

## Purpose and Objective Traceability

Harnesses are equal, but suppliers do not all offer the same actions. Where
one lacks an action, the engine must say so rather than pretend, and the
person and the application must be able to see that before they try it. This
deliverable has each adapter declare what its harness offers, has the core
and the API act on that declaration, and gives every harness without mid-turn
steer one honest fallback for a message sent while a turn runs: it waits and
is delivered when the turn ends.

It serves SOW-016 and SOW-017 under OBJ-004 and OBJ-008
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §13 and §14).

- **OUT-001** — A capability declaration in `IF-13` and `IF-03` covering at least `fork`, mid-turn `steer` and the supplier settings a harness offers, shown for each harness in the snapshot.
- **OUT-002** — The declarations of the Codex, Claude Code and Antigravity adapters.
- **OUT-003** — One shared turn-delivery queue in `MOD-02`.
- **OUT-004** — Conformance scenarios for the declared capabilities and the queue, and the regenerated bindings.

## Deliverable Definition — Ontology

**Terms.**

- *Capability Flag, Queued Send*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *Declared.* An adapter declares a capability only where its supplier offers it at its Tested Version and the adapter carries it out end to end. A capability the supplier offers but the adapter does not yet carry out is declared absent.
- *Turn-delivery queue.* The core's in-memory list, per receiving thread, of messages that wait for a running turn to end. Each entry keeps its sender: the person, or the thread that sent it.
- *Report.* A delivery that carries an ended turn's reply back to the thread whose message started that turn. Assignment produces reports; the queue carries them and marks them as reports.

**Boundary.**

- **CLM-001** — Offering or withholding actions in the interface by capability is `DEL-07-03`'s. Adopting the queue for assignment and removing `assignment/delivery.rs` are `DEL-02-04`'s. Fork and subagent visibility on Claude Code and Antigravity are `DEL-04-05`'s. The per-tool pre-approval capability is `DEL-05-02`'s, and the external-server auth capability is `DEL-05-03`'s. The harness-neutral access type is `DEL-02-05`'s. The file-discovering conformance runner and its baseline steps are `DEL-04-02`'s; this deliverable adds the capability-flag and queued-send scenario files and the capability-aware step verbs that `DEL-04-02`'s CLM-001 reserves to it, and scenario discovery stays file-driven (`DEL-04-02` AC-003).
- While `assignment/delivery.rs` remains beside the queue, the recorded assignment tests are the parity check that the two agree.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `IF-13` lets each adapter declare at least `fork`, mid-turn `steer` and the supplier settings it offers, and `IF-03` exposes each harness's declaration in the snapshot as typed data with generated bindings.
- **REQ-002** — Each adapter declares a capability only as the Ontology's *Declared* says. No capability or event is faked.
- **REQ-003** — An operation whose capability the thread's harness does not declare is refused with a typed error, and nothing is sent to the supplier. A `Send` during a running turn on a harness without `steer` is the one exception, handled by REQ-004.
- **REQ-004** — On a harness that does not declare `steer`, a `Send` during a running turn is queued and delivered when the turn ends, as a turn of its own. On a harness that declares `steer`, it steers the running turn as before.
- **REQ-005** — The queue delivers to each receiving thread in the order messages were sent, keeps each message's sender, drops what waits when the receiving thread is closed or archived or a sending thread is archived, and delivers a report so that the turn it starts sends no report.
- **REQ-006** — The queue is held in memory only. Nothing of it is written to disk, so a message waiting when the engine stops is not delivered.
- **REQ-007** — While `assignment/delivery.rs` remains, the recorded assignment tests pass unchanged.
- **REQ-008** — The change regenerates the bindings with `npm run bindings`, never by hand, and updates the Standing of PRD/REQ-011's fallback policy in `docs/PRD.md`.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: the interface's offering of actions (`DEL-07-03`), assignment's adoption of the queue (`DEL-02-04`), fork and subagents on Claude Code and Antigravity (`DEL-04-05`), the per-tool pre-approval capability (`DEL-05-02`), the external-server auth capability (`DEL-05-03`), the harness-neutral access type (`DEL-02-05`), and the conformance runner (`DEL-04-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — The snapshot shows each of the three adapters' capability flags, and the generated bindings carry their type and equal a fresh `npm run bindings`.
- **AC-002** — For each capability each harness declares, a conformance scenario performs the action; for each it does not, the API returns the typed refusal and the recorded frames show no request sent to the supplier.
- **AC-003** — On each harness without `steer`, a `Send` during a running turn arrives after the turn ends, as a turn of its own.
- **AC-004** — Messages from two senders queued on one thread arrive in the order sent, each with its sender; closing or archiving the receiving thread, or archiving a sending thread, drops what waits; a delivered report's turn sends no report.
- **AC-005** — The recorded assignment tests, `testkit::replay::assignment_access` among them, pass unchanged.
- **AC-006** — With a sentinel message queued, stopping the engine leaves no part of the sentinel in the engine's data directory.
- **AC-007** — The delivering change performs none of the acts CLM-001 assigns elsewhere and keeps the `MustHold` of `IF-03` and `IF-13`.

## Production and Verification Method — Praxeology

**Method choices.**

- The declaration is data an adapter returns through `IF-13`, so a harness's capabilities are read in one place and never inferred from its name.
- Each declared value is set from what the supplier offers at its Tested Version and is shown true or false by a scenario on that supplier's recorded frames, not by a table kept beside the code.
- One queue serves every harness; the assignment code keeps its own delivery only until `DEL-02-04` adopts this one.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (reads the snapshot on each harness's recorded frames, and runs bindings zero-drift): fails when a harness has no declaration or the bindings were not regenerated.
- **VER-002** — AC-002, executable check (conformance scenarios per harness and capability on recorded frames, with the supplier-bound requests observed): fails when a declared action does not work, or an undeclared one is attempted, faked or sent to the supplier.
- **VER-003** — AC-003, executable check (sends during a recorded running turn on each harness without `steer`): fails when the message is dropped, steers, interrupts, or arrives before the turn ends.
- **VER-004** — AC-004, executable check (queues from two senders, closes and archives threads, and delivers a report on recorded frames): fails when order or sender is lost, a dropped message is still delivered, or a report produces a report.
- **VER-005** — AC-005, comparison with a named reference (the recorded assignment tests under `crates/engine/fixtures/codex` at the base commit, run unchanged): fails when the queue changes what assignment delivers.
- **VER-006** — AC-006, executable check (searches the data directory's bytes for the sentinel after stopping with a message queued): fails when the queue is written to disk.
- **VER-007** — AC-007, judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001 and examines the change against the `MustHold` of `IF-03` and `IF-13` in `execution/_Decomposition/DECOMPOSITION.md` §12; fails when the diff does another deliverable's act or an adapter declares what its supplier does not offer.

## Governing Values and Decisions — Axiology

- **AX-001** — *Honest declarations.* Better is a person who learns what a harness cannot do before trying it. This is never bought by declaring an action the adapter cannot carry out, or by imitating one a supplier lacks.
- **AX-002** — *One delivery path.* Better is one queue for every harness and every sender, with the assignment copy deleted once it is adopted. This is never bought by losing a message's order or sender.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-016 OBJ-004 | REQ-001 REQ-008 | AC-001 | VER-001 | Each harness's flags in the snapshot; bindings regenerated with no drift |
| OUT-004 | SOW-016 OBJ-004 OBJ-008 | REQ-002 REQ-003 | AC-002 | VER-002 | Each declared action works and each undeclared one is refused before the supplier |
| OUT-003 | SOW-017 OBJ-004 OBJ-008 | REQ-004 | AC-003 | VER-003 | A mid-turn `Send` arrives after the turn on each harness without `steer` |
| OUT-003 | SOW-017 OBJ-008 | REQ-005 | AC-004 | VER-004 | Order, sender, cancellation and no report on a report |
| OUT-003 | SOW-017 OBJ-008 | REQ-007 | AC-005 | VER-005 | Recorded assignment tests pass unchanged |
| OUT-003 | SOW-017 OBJ-004 | REQ-006 | AC-006 | VER-006 | No sentinel text on disk after stopping with a message queued |
| OUT-002 | SOW-016 OBJ-004 | REQ-002 REQ-009 CLM-001 | AC-007 | VER-007 | The delivering diff, read against CLM-001 and the `MustHold` of IF-03 and IF-13 |
