---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-08-03
package_id: PKG-08
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-110, SOW-111, SOW-113]
package_objective_refs: [OBJ-011]
---

# Scope of Work — DEL-08-03 Incoming question admission

## Purpose and Objective Traceability

A question starts where the work is open. With two hosts available, can
the source keep the question and selection private until the person
chooses, and can only the permitted conversation receive and answer it?
This tests OBJ-011 under `docs/PRD.md` INT-02 and EXP-02 and the
decomposition's Examination and Integrated Path.

- **OUT-001** — Two-host Rust admission cases with independent observations of source disclosure, dispatch, delivery and return (SOW-110, SOW-111, SOW-113).

## Deliverable Definition — Ontology

Source egress is any transfer of question content or selection information,
including an identifying reference, beyond the simulated source. Host
admission is the decision to forward to Engine. A prior association recalls
a destination. It confers no permission. The caller, work source and
destination each have independent validity and grants in the case.

- **CLM-001** — `DEL-08-02` owns the local owner, indication and leased return. `DEL-08-01` owns saved-result handoff. This case supplies the incoming boundary, caller and grant changes. Engine and participating application owners decide actual source identification, verification, association and withdrawal under OQ-010.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Keep the question and selection at source until a unique host instance, project and thread are chosen. A name, thread ID or current focus alone cannot resolve ambiguity.
- **REQ-002** — Require a verified caller, authorized source and permitted live destination before forwarding. Recheck a prior association at use, including loss of the work reference. Require a fresh choice after expiry.
- **REQ-003** — Carry the chosen destination and indicated work through actual dispatch, answer and point-back despite changes of focus. Observe every candidate host and conversation.
- **REQ-004** — This case shall perform no act owned by another deliverable under CLM-001, including replacing the exchange (`DEL-08-02`) or making saved-result handoff (`DEL-08-01`) part of admission.

### Acceptance criteria

- **AC-001** — With two running hosts, colliding local project and thread names and several available threads, both absent and ambiguous choices produce zero question or selection egress, zero receipt by either host and no dispatch or turn.
- **AC-002** — For each host, a fresh authorized choice and a still-valid prior association each deliver exactly once. Only the intended host, project and thread receive the question and work reference. After focus moves to the other host and view, the answer and actual point-back still identify the original unsaved work in its owning view.
- **AC-003** — Independently reject an unapproved macro, another unverified process, an unauthorized or revoked source, a forbidden or withdrawn destination and a stale association. Closing the host, thread or view separately invalidates the corresponding choice. No denial submits a message, queues or steers work, starts a turn or exposes the indicated work through a return. Expiry requires reselection without fallback. A new authorized choice works.
- **AC-004** — The registered offline cases retain earlier discovery and distinguish simulated trust inputs, host decisions, observed Engine effects and unresolved real-world guarantees.

## Production and Verification Method — Praxeology

Use two distinct standard Engine instances and the DEL-08-02 exchange.
The example host uses public send, events, snapshots and application
tools. The enclosing driver controls synthetic callers and closure,
observes outgoing payloads at the source and actual receipts independently
at each host, and inspects supplier traffic. Keep observations from the
start of each attempt through a known completion or rejection and drain
pending work. Silence during a timeout cannot prove withholding.

- **VER-001** — Executable check. Tag question and selection separately. Try no choice, ambiguous names, a bare ThreadId shared by two hosts and current focus alone. Require zero source egress, host receipt, sends, queue entries, supplier requests or turn starts in each case. Detect partial disclosure even if later refused. Confirm the same observers see an authorized exchange.
- **VER-002** — Executable check fixes the expected route from the source choice before dispatch. For each positive case compare egress and both hosts' receipts, sends, actual supplier inputs, numbered events, leased caller context and returned answer with that route. Compare owner reads and point effects against the original objects and draft values. Reject duplicates or any other recipient or view.
- **VER-003** — Executable check. From a working association vary each AC-003 condition alone. Require zero egress wherever the source must withhold. Separately direct a request past that filter to each applicable host check. Witness ingress and the specific refusal there. For closed destinations verify no delayed delivery after reopening. Inspect both hosts through settlement for zero sends, queue changes, prompts, steering, new turns, disclosure on return or owner effects. Require reselection after expiry, no fallback and a successful fresh exchange.
- **VER-004** — Executable check compares test discovery with the registration through DEL-08-01 in `testkit/mod.rs` and exercises the new cases offline. Judgment by the independent reviewer reruns the disclosure and denial controls and checks CLM-001, actual observation points, unchanged recordings and test-only changes. Reject any inference of authenticated transport or live caller verification from simulated inputs.

## Governing Values and Decisions — Axiology

- **AX-001** — Prefer fewer assumptions about the source and less duplicated host code while keeping disclosure observable even when every receiving host would refuse. Report a reproduced gap as an unmet guarantee and leave the connection mechanism open.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-111 OBJ-011 | REQ-001 | AC-001 | VER-001 | Separate egress and ingress counts before choice with a working positive control |
| OUT-001 | SOW-110 SOW-111 OBJ-011 | REQ-002 REQ-003 | AC-002 | VER-002 | Independent route, dispatch, answer and owner observations for both hosts and both choice modes |
| OUT-001 | SOW-110 SOW-111 SOW-113 OBJ-011 | REQ-001 REQ-002 REQ-003 | AC-003 | VER-003 | Exercised refusals, zero delivery and turn counts, reselection and recovery |
| OUT-001 | SOW-111 OBJ-011 | REQ-004 CLM-001 | AC-004 | VER-004 | Preserved discovery and reviewed separation of simulated and observed behavior |
