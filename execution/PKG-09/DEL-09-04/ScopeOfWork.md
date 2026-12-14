---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-09-04
package_id: PKG-09
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-115, SOW-122, SOW-123]
package_objective_refs: [OBJ-012, OBJ-013]
---

# Scope of Work — DEL-09-04 Composition under host authority

## Purpose and Objective Traceability

Can a person use a familiar instrument or a custom control to make the same
change an agent can request through conversation? Carry OBJ-013 by comparing
permitted and forbidden actions through all three entries. Supply the human
authority and independent control comparison for OBJ-012, carried by
DEL-09-03 with DEL-09-01 and DEL-09-02 (PRD §§2–5, INT-03, INT-04, EXP-03,
PRD/REQ-008 and PRD/REQ-018).

- **OUT-001** — Runnable synthetic control examples using one existing test operation under distinct caller contexts.
- **OUT-002** — Route parity tests for actual results, narrowed access, saved controls and an unavailable calculation.

## Deliverable Definition — Ontology

A conversation uses a leased application tool. An instrument and a custom
control are separate human entries into a test host. A gesture expresses
intent. Its interpretation selects a requested action. The host chooses the
caller, execution location and permitted reach independently. A saved
control retains an arrangement of existing actions only. Agent authorship is
synthetic data. Qualifications include the basis and limits of the result,
such as an effect confined to the draft.

- **CLM-001** — `DEL-08-02` owns the indication association. `DEL-05-01` owns bridge admission. `DEL-09-02` owns the conditional operation and program rule. `DEL-09-03` owns interrupted work and recovery.
- **CLM-002** — The host decides what may execute and where before live use. The program owns the domain operation and calculations. Engine's owner decides reusable composition support separately under OQ-008. No generated code runs and no Engine runtime for it is in scope.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Exercise three distinct entries. Bind the conversation's actual caller and indicated work through a standard leased tool. Identify the person independently at both human entries and check current host authority with the program without a turn lease.
- **REQ-002** — Reuse one owner operation and rule across the entries. Preserve the intended objects, applicable inputs, qualifications and actual effects. Every route remains subject to both host and program limits.
- **REQ-003** — Generating, keeping and reopening a control confer no authority. A saved arrangement cannot reuse an earlier grant, run unapproved code, expand reach or supply a missing domain calculation.
- **REQ-004** — This deliverable shall perform no act owned by another deliverable in CLM-001, including changing the association (`DEL-08-02`), admission (`DEL-05-01`), conditional operation (`DEL-09-02`) or recovery (`DEL-09-03`). Preserve product contracts and previous registrations.

### Acceptance criteria

- **AC-001** — The conversation reaches the configured handler through the actual bridge under the intended project, thread and active turn. A call without that lease fails before the handler. Both human entries succeed with a currently authorized person and no turn running. An unknown or unauthorized person fails even with the same gesture, interpreted action or an unrelated active turn.
- **AC-002** — From equivalent initial work each entry applies the same allowed change once to the complete intended set, preserves the same qualifications and leaves every other object and saved version intact. A change to only the governing rule after selection defeats the edit in all three entries.
- **AC-003** — Narrow the host grant after a successful run so one affected object is forbidden. All three entries refuse the entire original edit, including a rerun of the saved custom control. A still-permitted change remains possible. With the host grant intact, a program denial independently prevents the same edit on every route.
- **AC-004** — Constructing, saving and reopening an agent-attributed control causes no execution. Without fresh host authorization its attempted run dispatches nothing. With authorization it can invoke only approved existing actions. An attempt to request an unavailable calculation identifies the missing capability without executing code, invoking a substitute or changing owner state.
- **AC-005** — Each local entry is exercised and all earlier tests remain discoverable. Only this case and its registration change. The comparison identifies what Engine mediates, what the host and program enforce and which conclusions require other evidence.

## Production and Verification Method — Praxeology

In `testkit/host_controls.rs` use a synthetic arrangement of existing
actions and the same draft operation as the other cases. For the
conversation, use only public Engine operations in the host. Send the opaque
indication through public `Engine::send` to the selected thread. Check the
host, project, thread and work pairing against delivery and the typed
`AppTools` call. The reference carries no grant. Send may steer or queue and
supplies no turn ID. Only the enclosing test scripts the supplier and drives
the real endpoint. Keep human entries local to the host. Trace actual entry,
authority decision, dispatch, owner mutations and returned result
separately. On a shared process endpoint, thread identity alone cannot
identify a late sender after another turn starts on that thread.

- **VER-001** — Executable check. Observe distinct entries, identities and grant decisions. Pair delivered references and events with real handler context. Under a valid lease isolate host, project and thread mismatches as in DEL-08-02/VER-003 and test expiry separately. Require handler entry without execution. After the admitted turn ends, probe the same live endpoint with a fresh ID before any replacement turn. Require bridge refusal and no handler entry. On each human route observe success without bridge call or new turn, then deny unknown or unauthorized callers even during another turn. Inspect dispatch and owner state.
- **VER-002** — Executable check enumerates all three routes from AC-001 and requires a distinct observed invocation of each. Compare each report and actual mutation history with independently seeded draft identities, expected before and after values and qualifications, including unrelated and saved objects. Reject empty or equal-count wrong sets. Change only the rule after selection. Require the owner decision to reject the stale basis with no writes on each route.
- **VER-003** — Executable check runs each entry before and after narrowing, including reopening the previously successful custom control. Observe a current grant check on each attempt, no unauthorized execution or partial writes, then a successful in-grant operation per route. Restore host permission and isolate a program veto. Require refusals at the intended authorization boundary, including a valid lease on the agent route. Compare independent mutation histories and all affected and untouched state with pre-attempt snapshots.
- **VER-004** — Executable check. Vary authorship with grants fixed. Require no execution on construction, save or reopen, and no dispatch on an initially unauthorized run. After an authorized successful run, save and reopen again with object rights intact but no fresh run authorization. Require zero dispatch. With run permission, separately request an existing unapproved action, present an inert code-like payload as data and request an absent calculation. Inspect decisions, actual destinations, counts and owner effects. Require no execution, bypass or substitute and an explicit gap for the absent calculation.
- **VER-005** — Judgment by the independent reviewer of the delivering change checks the diff and entry paths against CLM-001, CLM-002 and IF-03, IF-10 and IF-17, including the absence of generated code execution or alternate effect paths. Compare discovery with the prior listing plus this case, rerun the route and narrowed-grant comparisons and check the limits claimed against the observations.

## Governing Values and Decisions — Axiology

Prefer less duplicated domain logic by reusing one operation. Never collapse
the separate caller checks or use route agreement as proof of correctness. A
missing guarantee remains unmet even when reproduced. These examples
establish no supplier-native interaction, live caller authentication or safe
execution environment for generated software.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-115 SOW-122 OBJ-012 OBJ-013 | REQ-001 | AC-001 | VER-001 | Leased tool call and refusal versus two independently identified human entries and denials |
| OUT-002 | SOW-122 OBJ-013 | REQ-002 | AC-002 | VER-002 | Three complete effect comparisons with preserved qualifications and isolated rule refusals |
| OUT-002 | SOW-115 SOW-122 SOW-123 OBJ-012 OBJ-013 | REQ-002 REQ-003 | AC-003 | VER-003 | Grant changes, saved rerun, allowed controls and separate program vetoes with actual effects |
| OUT-001 | SOW-123 OBJ-013 | REQ-003 | AC-004 | VER-004 | Host execution decisions, restricted destinations and missing operation with zero unauthorized work |
| OUT-002 | SOW-115 SOW-122 SOW-123 OBJ-012 OBJ-013 | REQ-004 CLM-001 CLM-002 | AC-005 | VER-005 | Reviewed separation, complete registration, exercised entries and explicit evidence limits |
