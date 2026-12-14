---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-09-03
package_id: PKG-09
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-117, SOW-118, SOW-119, SOW-120]
package_objective_refs: [OBJ-012]
---

# Scope of Work — DEL-09-03 Custody and recovery

## Purpose and Objective Traceability

After the person stops a turn, can they tell which work continued and
whether it is safe to try again? Carry OBJ-012 by comparing reports with
owner effects before and after interruption, alongside DEL-09-01's access
limits, DEL-09-02's conditional action and DEL-09-04's independent controls
(PRD §§2–5, INT-03, EXP-02, PRD/REQ-008 and PRD/REQ-018).

- **OUT-001** — Interrupted-operation cases with concurrent owner work, targeted cancellation and inspection before retry.
- **OUT-002** — Later-consent cases comparing a fresh human action with a request in a new turn.

## Deliverable Definition — Ontology

Bridge admission reaches the application handler. Owner admission gives the
application custody of identifiable work beyond the handler future. Turn
Stop withdraws the lease. Operation cancellation is a separate request to
the program. A caller missing confirmation can know less than the owner. An
unchanged value while work is pending cannot establish final failure.

- **CLM-001** — `DEL-08-02` owns the indication binding. `DEL-09-02` owns the operation, rule and observable state. `DEL-05-01` owns bridge leases and pending handler withdrawal. `DEL-09-04` owns the three-control comparison.
- **CLM-002** — The host checks the caller and retains admitted work. The program decides cancellation support, completion and evidence of effects. Engine and host owners decide the real delayed route, cancellation and recovery guarantees under OQ-011 and live write protection under OQ-007.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Exercise public `Engine::interrupt` after owner admission under a real leased application call. Separate loss of the handler and refusal of further calls from the owner's ability to identify and finish the work.
- **REQ-002** — Where the owner can identify and stop the intended operation, cancel that operation alone. Otherwise preserve uncertainty or report the actual limit. Stop cannot undo an applied edit.
- **REQ-003** — Distinguish loss of confirmation from confirmed failure. Inspect the owner's actual work and outstanding activity before retry. Prevent duplicate effects and require current permission and conditions for any new attempt.
- **REQ-004** — Acceptance after turn end never renews its lease. Compare execution by a newly authorized person with a new request through a separately observed active turn. Each route must check its own caller, current grants and original inputs.
- **REQ-005** — This deliverable shall perform no act owned by another deliverable in CLM-001, including changing the binding (`DEL-08-02`), operation (`DEL-09-02`), lease handling (`DEL-05-01`) or control comparison (`DEL-09-04`). Preserve earlier test registrations and product contracts.

### Acceptance criteria

- **AC-001** — An admitted operation remains identifiable and can finish exactly once after turn Stop drops the waiting handler. A fresh, otherwise valid late call on the same live endpoint is refused before reaching the handler. A change already made before Stop remains applied.
- **AC-002** — With two distinct operations simultaneously admitted and pending, a supported cancellation reaches only the selected owner operation. It prevents that pending effect and the other operation finishes exactly once. An unknown identity, unsupported cancellation or a request after application yields no false success, misdirected cancellation or rollback.
- **AC-003** — Lost confirmation after admission leaves the caller uncertain both when the effect occurred and when it did not. Independent inspection resolves each settled outcome, including its exact objects and values. Confirmed failure is distinguishable. No retry occurs before inspection, during unresolved work or after confirmed application. Only established nonapplication with current authorization and matching conditions permits a retry.
- **AC-004** — Once a proposing turn ends, later consent alone makes no change and admits no further call on that lease. With unchanged valid conditions, a fresh human action without a lease and a request reaching a newly leased handler each apply the intended operation once in separate runs. Neither route inherits the earlier caller's authority.
- **AC-005** — On each later route, isolated grant withdrawal, a changed contributing draft input or a changed rule pack defeats the original proposal, with no partial effects. Declining preserves intervening manual edits and triggers neither an operation nor a fresh turn.
- **AC-006** — The local cases run and remain discoverable with every predecessor. The comparison separates Engine observations from host and owner evidence and identifies residual uncertainty and limits of independent control. Only this case and its test registration change.

## Production and Verification Method — Praxeology

Use `testkit/custody_recovery.rs` and the same synthetic owner operation.
For each indication the host keeps the original host, project, thread and
work binding locally. It uses public `Engine::send` and the configured
`AppTools` handler. Verify actual delivery and typed caller context. A send
may steer or queue and supplies no turn ID. Its opaque reference conveys no
grant. The enclosing driver alone scripts the supplier, uses the actual MCP
endpoint and controls the pauses. Observe admission, handler drop, owner
activity, replies and mutations separately. Identify work by the owner's
reference, independent of request IDs, tool items or the current thread.

Probe late calls on the same live endpoint before any replacement turn.
Once the same thread starts another turn, its ID alone cannot distinguish
an old sender from a current one on a shared process endpoint.

- **VER-001** — Executable check holds the reply after admission, interrupts before effect in one run and after effect in another, witnesses handler drop and probes with a fresh request ID after withdrawal while no replacement turn runs. Require a bridge refusal on that same live endpoint, no extra handler entry, and the exact expected owner change once after releasing pending work. Use an admitted call on that endpoint before Stop as the positive control.
- **VER-002** — Executable check. Hold two distinct targets pending after owner admission on the same host, thread and turn. Stop, witness both waiting handlers drop and both owner operations still pending. Cancel by owner ID, selecting each in separate runs. Check recipient, response, terminal states, mutation counts and full before and after values. Only the other effect completes once. Repeat with unknown ID, unsupported cancellation and completed target. Reject false success or rollback and let unaffected work finish.
- **VER-003** — Executable check. Suppress confirmation both with effect and with settled nonapplication. Derive the caller's initial report from actual bridge output or loss of reply, without the driver's expected verdict or owner history. Contrast a delivered failure. Compare subsequent reports with inspection results and independent owner histories. Inspect while pending and values unchanged. Require uncertainty and no retry even after that inspection. Also attempt retry before inspection, with inspection unavailable, after success and after established nonapplication. Trace IDs, inspection order, dispatch counts and complete effects. Require one retry after confirmed nonapplication with fresh authority and matching inputs. Require none on revoked access or stale inputs. Reject duplicate or collateral writes.
- **VER-004** — Executable check. After the proposing turn ends, probe its expired lease with fresh IDs before and after consent, before any new turn. Require no execution until a fresh authorized action. Compare a distinct identified human without lease or bridge call with a new public send, observed new turn and matching leased caller. Check binding and exact effects. Isolate host, project and thread mismatches as in DEL-08-02/VER-003 and expiry separately. Keep agent calls genuinely leased and require zero execution for invalid bindings on either route.
- **VER-005** — Executable check. Keep the proposer's rights intact. Independently try an unknown and an unauthorized later caller on each route, with a valid new lease for the agent. Require a current caller decision and denial even though the proposer could act. Then change one condition per run after proposal, withdrawing host or program permission or changing draft input or rules. Observe each refusal at its own boundary, zero writes and intact state. Decline separately after manual change and inspect outbound requests, turn events and owner attempts through settlement.
- **VER-006** — Judgment by the independent reviewer of the delivering change compares test discovery with the predecessor plus this case and the diff with CLM-001, CLM-002 and IF-03, IF-10 and IF-17. Rerun interruption, competing cancellation, lost replies and later consent. Check that the conclusions distinguish witnessed effects, missing guarantees and untested live behavior.

## Governing Values and Decisions — Axiology

Prefer fewer recovery steps when the program can establish a final outcome.
Never trade an unresolved effect for an apparent failure or rely on turn
history as proof of completion. A reproduced missing guarantee remains unmet
even if the comparison is complete. Scripted calls and synthetic program
state cannot establish real cancellation, durability or supplier behavior.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-117 SOW-118 OBJ-012 | REQ-001 | AC-001 | VER-001 | Stop, missing reply, fresh late refusal and independent effect in both orderings |
| OUT-001 | SOW-118 OBJ-012 | REQ-002 | AC-002 | VER-002 | Concurrent identities, cancellation recipients, supported and limited outcomes and exact effects |
| OUT-001 | SOW-117 SOW-119 OBJ-012 | REQ-003 | AC-003 | VER-003 | Separate caller and owner traces with inspection before the sole safe retry |
| OUT-002 | SOW-120 OBJ-012 | REQ-004 | AC-004 | VER-004 | Expired lease refusals, two independently authorized routes and matching effects |
| OUT-002 | SOW-117 SOW-120 OBJ-012 | REQ-004 | AC-005 | VER-005 | Refusals by changed condition on each route and intact work on decline |
| OUT-002 | SOW-117 SOW-118 SOW-119 SOW-120 OBJ-012 | REQ-005 CLM-001 CLM-002 | AC-006 | VER-006 | Reviewed discovery, test-only changes, reproduced outcomes and limits |
