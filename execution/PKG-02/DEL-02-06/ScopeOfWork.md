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

The caller supplies the selected Engine instance with a project, existing
thread, message and settings. Only a publicly idle thread is eligible.
Pending questions and approvals, even between turns, preclude admission.
So does known background work that can start a session turn. Earlier
deliveries, incomplete starts and adapter activity can occupy a thread
that still appears idle. Check through the adapter's admission point,
including work already known to the transport before its public event.
A conditional request never waits behind another admission or turn.

The public contract must let a host discover from the declared
capabilities which settings require session preparation. Codex takes
turn-local choices with the prompt. Claude Code and Antigravity apply
session choices separately. The host can use `harness_options`
to prepare the session and choices before asking. Specified values must match
the open session at admission. Do not open or reconfigure a session to
satisfy them. Omitted values keep the current selection subject to the
existing limits on Full access. A previously selected Full mode never
suffices by itself. A needed change requires a separate host action.

Acceptance identifies the Engine turn the adapter admitted. Codex supplies
its turn ID. The session adapters create theirs locally and a later history
load can assign different IDs. Admission alone cannot establish supplier
receipt, completion or an application effect. A definite non-admission
neither sends nor retains the message and applies none of its settings.
Operational failures can leave delivery uncertain. A supplier can act
outside what Engine observes.

- **CLM-001** — DEL-02-03 retains ordinary steering and queued delivery. DEL-02-04 owns assignment and reports. DEL-05-01 owns bridge admission. DEL-07-01 owns the generation mechanism. This addition uses their existing boundaries and delivers the conditional part of DEL-02-05/AC-003 and DEL-02-05/VER-003.
- **CLM-002** — The host owns its choice of instance, caller, authority, work reference and retry. A fresh turn can receive later instructions. Its ID cannot prove intent, unchanged history, an exclusive turn or continuing permission. The source must independently preserve its destination choice. IF-14 stays unchanged.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Check the selected project and existing thread together. Preserve declared capabilities, input checks, access limits and supplier-specific settings. Never substitute another destination or apply a session change speculatively.
- **REQ-002** — Admit only on an idle thread with no earlier work holding it. Make the decision with the delivery and adapter state, including relevant activity learned during admission. A busy attempt sends no prompt, issues no steer, enters no waiting list and never starts later.
- **REQ-003** — Return the accepted turn ID or definite non-admission as distinct typed outcomes. Keep errors separate. Do not infer acceptance from message text or event order, or automatically repeat an uncertain submission.
- **REQ-004** — Expose the same operation to desktop hosts through the single declaration. Preserve ordinary send, the composer, assignment, bridge and containment behavior.
- **REQ-005** — Show how two hosts use the result without treating a turn ID as authority, a message identity or a guarantee of effect.

### Acceptance criteria

- **AC-001** — On every harness a matching idle request starts one turn with the chosen input and settings. Its returned ID agrees with the admitted turn in the selected thread and project. Two successive admissions of identical text have distinct turn IDs.
- **AC-002** — A mismatched or missing destination, removed project, archived thread, subagent or undeclared input fails before prompt dispatch. A different valid thread stays usable. Ordinary and conditional starts preserve explicit choices and existing access limits. A refused conditional attempt cannot change live or saved settings or expand access, even temporarily. An unprepared session or mismatched session choice withholds the prompt.
- **AC-003** — On each harness refuse a busy request without steering, queueing, sending or later dispatch. Include a turn awaiting approval or an answer, earlier queued work, internal messages and reports, and an unresolved Stop. The first eligible explicit request after settlement can start.
- **AC-004** — A competing conditional request cannot enter behind a start in flight even when a snapshot looks idle. Dropping the first caller, receiving an early turn end or discovering activity at the adapter cannot open a path for a delayed send. A refusal or failure releases only its own reservation.
- **AC-005** — Loss of confirmation after the supplier receives the prompt never produces a definite non-admission or an automatic retry. A leased call may precede the result. The host can withhold an unmatched call and check a fresh one against the actual accepted turn. Stop still withdraws the lease without undoing admitted work.
- **AC-006** — The generated client exercises both outcomes through Tauri with the declared permission. With the command denied, no request reaches Engine. The fake admits only matching idle targets. Replay rejects an unrecorded choice. Existing clients within Engine build against the generated contract.
- **AC-007** — Two hosts with different work and withdrawal rules keep their own choices through focus changes and late replies. A refused request can be withdrawn locally. A different valid reference does not silently redirect either example. Later consent requires a new decision and current authority.
- **AC-008** — All earlier send, assignment, containment and comparison checks remain effective. The public contract states the limits of the evidence and the consuming application changes needed at adoption. No stored request registry, new permission model or change to ordinary send is introduced.

## Production and Verification Method — Praxeology

Exercise the assembled standard Engine. Use independent observations of
supplier inputs and host effects. Permit stand-ins to control order and
hold acknowledgements. Keep a recorded exchange distinct from a live
exercise. No test driver supplies the host's selection from a later echo.

### Refusal controls

For each busy case, obtain the definite refusal while the competing work
is still held. Inspect all supplier prompts and steers, queue transitions
and turns through settlement. Require zero conditional dispatch or
queueing, including inside the adapter. Check the other work in order
and show that a fresh explicit attempt succeeds once eligible. An error,
a timeout and silence by themselves cannot establish the refusal.

In VER-002 through VER-004 check the absence of configuration changes
on refusal. Vary mode and model independently in a prepared session.
Compare supplier frames and actual settings before, during and after
each attempt against a control with no competing request. Check the
snapshot, reopen the thread and check saved settings. Compare the
access of supplier work and a subsequent peer delivery. Race a
supplier's own turn against an attempted access increase. Fail on any
intermediate change from the conditional attempt, even if reversed.
Separately exercise successful and partly failed explicit preparation.
A mismatch must withhold the message, with no speculative configuration
or launch to change the mode.

### Checks

- **VER-001** — Comparison with a named reference. Retain the ordinary Tested Version `start_and_send` recordings and repeat the idle send against those frames on all three harnesses. Executable check on each harness submits identical input twice with the same settings. Separately select non-default settings. Observe native configuration during explicit preparation and check the conditional request uses those settings without changing them. Vary one expected value at a time. Inspect the actual turn inputs and Codex settings. Compare each returned ID with the Codex start reply or that native turn's creation, with its event stream and an IF-10 handler on the selected project and thread. Require distinct IDs.
- **VER-002** — Executable check varies each invalid destination and subagent case and each unsupported input separately. Observe typed error, unchanged queue, no prompt and no turn, then a usable control. On both Claude Code and Antigravity try an existing thread without an open session and again with an exited session. Require typed withholding, no launch, no supplier frames and unchanged settings in each case. Explicitly prepare each session and require a successful fresh attempt. Apply the refusal controls above. Check ordinary and conditional supplier policies independently against the declared access limits for each harness. Include assigned Codex bounds, restricted Claude Code refusal of Full access, explicit confirmation for Full access, refusal to reuse it implicitly, ordinary downgrade when no longer requested and absence of a saved Full grant.
- **VER-003** — Executable check on each adapter attempts the conditional call during a running turn, approval and question. Include a between-turn request and background work able to begin a turn. Hold the old turn unended after Stop returns, including a Codex timeout and native acknowledgement. With public status idle, pause delivery of earlier work after its turn ends and before claim. Separately pause recovery of an uncertain delivery. Exercise ordinary messages, peer messages and reports, including their original order. Hold a peer message and a report in flight independently of host sends. Apply the refusal controls above, including configuration and later delivery.
- **VER-004** — Executable check on every adapter holds a start in flight including after its caller leaves. While held, try another request after both a busy refusal and an invalid competitor. Exercise a first start that fails, an end before acknowledgement, an internal delivery and unrelated-thread progress. A failing older attempt must not release a newer one. Attempt twice on a Codex resume reporting active before letting it become idle. A start response reusing a known running turn cannot count as a fresh acceptance. Exercise native activity during preparation and Claude Code's own turn between receipt of its init and publication. Observe the adapter's pending input and outgoing frames independently. Apply the refusal controls above, including the access-change race and settings after reopening.
- **VER-005** — Executable check lets an early leased call reach the host before the start reply. Withhold work until matched, admit a fresh matching call, and reject a wrong turn after acceptance. Lose the start reply separately after handler entry. Require an error distinct from refusal and no repeat. Fail a native prompt write after local admission and distinguish the failed turn from a refusal. Interrupt admitted work and compare lease withdrawal and owner outcome independently.
- **VER-006** — Executable check uses the typed client and real Tauri dispatch with the generated application ACL enabled. With the command granted, check both outcomes and compare the ID with the handler and thread read, including an operation failure. Remove the grant and observe denial before Engine entry, no turn and no supplier input. Reject busy, wrong or removed project and subagent attempts in the fake. Reject absent and ordinary-send evidence in replay. Regenerate bindings, commands and ACL, typecheck and build a clean consumer.
- **VER-007** — Executable check uses public interfaces in two host examples. Change a copy or focus and attempt a crossed return with both references valid. Retire the other host's arrangement after a definite conditional refusal, with an earlier reply in flight. Verify withdrawal locally, no delayed prompt or turn, actual reads, destinations and the original association of the late reply. Exercise later consent with fresh and revoked authority separately.
- **VER-008** — Executable check reruns prior discovery, ordinary steering and queueing, assignment, contained replays, host comparisons and the complete thin path. Judgment by the independent reviewer of the delivering change checks CLM-001, CLM-002, affected Interfaces, harness-neutral naming and meaning, discoverable preparation rules, unchanged retention and supplier authority, documented client and ACL adoption, ID lifetime, later steering, and the limits of attribution and recovery after loss of confirmation.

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
