---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-06
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-150]
package_objective_refs: [OBJ-004, OBJ-010, OBJ-011]
---

# Scope of Work — DEL-02-06 Conditional turn admission

## Purpose and Objective Traceability

A host may need to hold a question about selected work until it can start
a turn of its own. Another participant can already be starting work in the
same conversation while a snapshot still looks idle. Let the host retain a
declined message and decide whether to offer it again. On acceptance, give
it the turn identity needed to check a return against its own choice.

SOW-150 serves OBJ-004 through a common operation on all three harnesses,
OBJ-010 through the Rust and desktop interfaces and OBJ-011 through two
independent host uses. It supports INT-02 and preserves PRD/REQ-001,
PRD/REQ-008, PRD/REQ-010, PRD/REQ-011, PRD/REQ-014, PRD/REQ-018 and
PRD/REQ-019.

- **OUT-001** — A typed conditional start on an existing standard conversation, through IF-03, IF-13 and IF-17.
- **OUT-002** — Its generated desktop command, permission and client under IF-07 and IF-08.
- **OUT-003** — Executable host examples and the limits of the result.

## Deliverable Definition — Ontology

The caller supplies a project, thread, message and settings to the selected
Engine instance. A conditional start can take the conversation only when
Engine observes it idle and can reserve it for immediate delivery. The
reservation covers competing starts and deliveries, including those inside
Engine. An adapter may discover activity after the core's check. Opening or
configuring a session can take time. No request may wait behind another
turn for that turn to finish.

Acceptance identifies the Engine turn the adapter admitted. Codex supplies
its turn ID. The session adapters create theirs locally. Admission alone
cannot establish supplier receipt, completion or an application effect.
Definite non-admission for lack of idleness means the message was neither
sent nor retained for later delivery. Other failures can leave delivery
uncertain.

- **CLM-001** — DEL-02-03 retains ordinary steering and queued delivery. DEL-02-04 owns assignment and reports. DEL-05-01 owns bridge admission. DEL-07-01 owns the generation mechanism. This addition uses their existing boundaries and delivers the conditional part of DEL-02-05/AC-003 and DEL-02-05/VER-003.
- **CLM-002** — The host owns its choice of instance, caller, authority, work reference and retry. A fresh turn can receive later instructions. Its ID cannot prove intent, unchanged history, an exclusive turn or continuing permission. The source must independently preserve its destination choice. IF-14 stays unchanged.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Check the selected project and existing thread together. Preserve declared capabilities, input checks, access limits and supplier-specific settings. Never substitute another destination.
- **REQ-002** — Admit only on an idle thread with no earlier work holding it. Make the decision with the delivery and adapter state, including relevant activity learned during admission. A busy attempt sends no prompt, issues no steer, enters no waiting list and never starts later.
- **REQ-003** — Return the accepted turn ID or definite non-admission as distinct typed outcomes. Keep errors separate. Do not infer acceptance from message text or event order, or automatically repeat an uncertain submission.
- **REQ-004** — Expose the same operation to desktop hosts through the single declaration. Preserve ordinary send, the composer, assignment, bridge and containment behavior.
- **REQ-005** — Show how two hosts use the result without treating a turn ID as authority, a message identity or a guarantee of effect.

### Acceptance criteria

- **AC-001** — On every harness a matching idle request starts one turn with the chosen input and settings. Its returned ID agrees with the admitted turn in the selected thread and project. Two successive admissions of identical text have distinct turn IDs.
- **AC-002** — A mismatched or missing destination, removed project, archived thread, subagent or undeclared input fails before prompt dispatch. A different valid thread stays usable. Neither the conditional path nor ordinary send expands access.
- **AC-003** — On each harness refuse a busy request without steering, queueing, sending or later dispatch. Include a turn awaiting approval or an answer, earlier queued work, internal messages and reports, and an unresolved Stop. The first eligible explicit request after settlement can start.
- **AC-004** — A competing conditional request cannot enter behind a start in flight even when a snapshot looks idle. Dropping the first caller, receiving an early turn end or discovering activity at the adapter cannot open a path for a delayed send. A refusal or failure releases only its own reservation.
- **AC-005** — Loss of confirmation after the supplier receives the prompt never produces a definite non-admission or an automatic retry. A leased call may precede the result. The host can withhold an unmatched call and check a fresh one against the actual accepted turn. Stop still withdraws the lease without undoing admitted work.
- **AC-006** — The generated client exercises both outcomes through Tauri with the declared permission. With the command denied, no request reaches Engine. A test double or replay cannot invent acceptance. Existing clients within Engine build against the generated contract.
- **AC-007** — Two hosts with different work and withdrawal rules keep their own choices through focus changes and late replies. A refused request can be withdrawn locally. A different valid reference does not silently redirect either example. Later consent requires a new decision and current authority.
- **AC-008** — All earlier send, assignment, containment and comparison checks remain effective. The public contract states the limits of the evidence and the consuming application changes needed at adoption. No stored request registry, new permission model or change to ordinary send is introduced.

## Production and Verification Method — Praxeology

Exercise the assembled standard Engine. Use independent observations of
supplier inputs and host effects. Permit stand-ins to control order and
hold acknowledgements. Keep a recorded exchange distinct from a live
exercise. No test driver supplies the host's selection from a later echo.

- **VER-001** — Comparison with a named reference. Use the Tested Version recordings of `start_and_send` on Codex, Claude Code and Antigravity. Keep ordinary replay and repeat the idle send through conditional admission. Check exact input, settings and the turn carrying the answer. Executable check with repeated text compares the returned ID with the Codex start reply or the native turn at its creation, and with the public stream and a leased handler. A coincidentally matching next event is insufficient.
- **VER-002** — Executable check varies each invalid input and binding separately. Observe the typed error, unchanged waiting list, no supplier prompt and no new turn. Include unavailable attachment and mention support. Exercise a valid control and compare selected settings and access with the ordinary path.
- **VER-003** — Executable check holds a turn open on each adapter. Require definite refusal before releasing it. Inspect every outbound prompt and steer, queue events and resulting turns through settlement. Include waiting questions and approvals, an unconfirmed Stop, a peer delivery and report, and a waiting ordinary message. Observe the original work in order, followed only by a fresh explicit submission.
- **VER-004** — Executable check holds a start before acknowledgement against another sender and a single host sender against Engine-internal delivery. Exercise an abandoned caller, an end before acknowledgement, a refused first start, active Codex resume and native supplier activity during preparation. Require refusal while held and no delayed input after release. Check recovery and progress on an unrelated thread.
- **VER-005** — Executable check admits a call before the start reply, withholds work until matched and then exercises a new call. Separately lose the start reply after observing handler entry. Require an error distinct from refusal and observe no repeat. Interrupt admitted work and compare the lease and owner outcome independently.
- **VER-006** — Executable check uses the typed client and real Tauri dispatch. Compare the accepted ID with the tool call and thread read, including a failed operation on an accepted turn. Check busy and denied requests independently. Regenerate bindings, commands and ACL, exercise fake and recorded clients, typecheck and build the clean consumer.
- **VER-007** — Executable check uses public interfaces in two host examples. Change a copy or focus and attempt a crossed return with both references valid. Retire a second host's arrangement with a request withheld and an earlier reply in flight. Check actual reads, destinations and reply association, then exercise later consent with fresh and revoked authority separately.
- **VER-008** — Executable check reruns prior discovery, steering and queueing, assignment, contained replays, host comparisons and the complete thin path. Judgment by the independent reviewer of the delivering change checks the diff and observations against CLM-001, CLM-002 and the affected Interface contracts, including a later ordinary steer and the distinction between admission and effect.

## Governing Values and Decisions — Axiology

Prefer less coordination in each host by reusing Engine's delivery order
and the adapter's own evidence. Preserve the host's ability to withhold
work when that evidence runs out. Minimize new state and keep ordinary
use unchanged.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-150 OBJ-004 OBJ-011 | REQ-001 REQ-003 | AC-001 | VER-001 | Three replays and independent turn identity |
| OUT-001 | SOW-150 OBJ-004 | REQ-001 | AC-002 | VER-002 | Isolated refusals with positive controls |
| OUT-001 | SOW-150 OBJ-004 OBJ-011 | REQ-002 | AC-003 | VER-003 | No conditional delivery through settlement |
| OUT-001 | SOW-150 OBJ-004 | REQ-002 | AC-004 | VER-004 | Competing work and recovery |
| OUT-001 | SOW-150 OBJ-011 | REQ-003 REQ-005 | AC-005 | VER-005 | Early call, lost confirmation, Stop and custody |
| OUT-002 | SOW-150 OBJ-010 | REQ-004 | AC-006 | VER-006 | IPC, permissions, bindings and consumer |
| OUT-003 | SOW-150 OBJ-011 | REQ-005 | AC-007 | VER-007 | Two independent uses and fresh authority |
| OUT-003 | SOW-150 OBJ-004 OBJ-010 OBJ-011 | REQ-004 CLM-001 CLM-002 | AC-008 | VER-008 | Regression checks and boundary judgment |
