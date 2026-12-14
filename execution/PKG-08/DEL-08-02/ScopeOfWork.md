---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-08-02
package_id: PKG-08
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-109, SOW-110, SOW-112, SOW-113]
package_objective_refs: [OBJ-011]
---

# Scope of Work — DEL-08-02 Indication and return

## Purpose and Objective Traceability

A person points to unsaved work and asks about it in a chosen conversation.
Can the agent point back to what it actually read after the person has
moved on? This first standard-session exchange serves OBJ-011 under
`docs/PRD.md` INT-02 and EXP-02 and the decomposition's Examination and
Integrated Path. It stands alone, without inbound routing or saved handoff.

- **OUT-001** — A typed Rust example with a local work owner, two views and a host that pairs each indication with a conversation (SOW-109, SOW-110, SOW-112).
- **OUT-002** — Executable round trips, follow and expiry cases with a separate scripted supplier driver (SOW-109, SOW-110, SOW-112, SOW-113).

## Deliverable Definition — Ontology

The host chooses where to ask and inspect the answer. An indication pairs
one host instance, project and thread with an owner reference to a view,
objects and their basis. A fixed indication preserves what was pointed to
where available. Following means explicitly asking the owner to resolve
a selection again. Neither choice grants access.

- **CLM-001** — `DEL-08-03` owns incoming admission across hosts. `DEL-09-01` owns connection substitution. `DEL-05-01` owns bridge admission and attribution. The example host checks the binding and current grant. The local owner defines object identity, resolution and the visible effect of pointing.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Start in an existing idle thread. Send a question and distinct opaque local reference per indication through public `Engine::send`. Have the scripted supplier use the received reference through Engine's leased bridge. Resolve only after checking the receiving host, actual caller project and thread, active turn context and current authority.
- **REQ-002** — Preserve both indications when a second is sent in the same conversation before the first response. Return what was read and point back to those objects in the owning view, independently of later focus, drafts and selection.
- **REQ-003** — Distinguish fixed from explicit follow. Require a fresh choice on expiry of either reference. Reject a mismatched binding or withdrawn access without resolving work under it.
- **REQ-004** — This case shall perform no act owned by another deliverable under CLM-001, including incoming admission (`DEL-08-03`), substitution (`DEL-09-01`) or changing bridge admission or attribution (`DEL-05-01`).

### Acceptance criteria

- **AC-001** — With two conversations and two views, send two questions about different work to the same chosen conversation before the first reply. Both questions arrive there alone, each with its own reference. Each return through the application tool carries that reference under the correct caller's lease and reaches the intended conversation and owning view.
- **AC-002** — After focus switches and draft values change, each fixed result and its point-back match the indicated objects. With the original drafts retained, both results identify their respective unsaved values. Reapplying a changed filter only by explicit choice yields the new objects despite equal counts. A zero-row read cannot pass for the indicated three.
- **AC-003** — Expire the conversation and work separately. Each requires reselection with no fallback to an active thread, other view or saved copy. An otherwise valid reference presented under a different host binding, project or thread, or after grant withdrawal, yields no work or pointing. A fresh authorized choice succeeds.
- **AC-004** — The local owner, bindings and driver can support later reference uses without private Engine access by the host. Registration adds the first case while preserving existing tests. Evidence identifies the respective Engine and host contributions and the limits of simulated behavior.

## Production and Verification Method — Praxeology

Use `Message.text` for the local reference. Keep grants and the association
out of the message and add no persistent record. The example uses the public
IF-03 API re-exported by IF-17, including `AppTools`, snapshots and numbered events.
Only the enclosing test may arrange the scripted transport, observe supplier
frames and drive the actual IF-10 endpoint. A successful send may steer or
queue and returns no turn ID. Follow actual delivery through completion,
including any wait. When steering puts both questions in one turn,
caller fields identify the turn but cannot by themselves identify the
question behind a call. Keep the expected question and target in the
observer, independently of the supplier's echo and the host lookup.
A scripted response establishes no live supplier ability.

- **VER-001** — Executable check starts with an idle thread, holds the first reply until the second send, captures actual supplier inputs and uses their references for fresh bridge requests. Derive each scripted answer from the corresponding tool reply. Match both calls' typed project, thread and turn to observed delivery and running turns, inspect the tool replies and returned answer events, and compare both conversations and owner point targets with the original choices. Fail on missing, extra or crossed returns in the faithful exchange. As controls, swap two valid references within one turn, then omit, invent and expire a reference separately. Compare each intended target with the actual arguments, caller fields, owner reads and pointing. Reject a check that accepts the wrong target merely because the supplied reference resolves. Report any undetectable substitution as a limit of the route without assuming Engine can infer intent.
- **VER-002** — Executable check records owner identities, saved and draft values independently before each indication, including three fixed rows and a second distinct set. Vary focus, values and filter membership before resolution. Compare complete read traces, returned values and actual view targets against the original sets and a separately computed follow set. Feed the same comparison empty coverage and equal-sized wrong identities and require both to fail.
- **VER-003** — Executable check varies one invalidation at a time with a valid alternative in focus. Observe the request for a new choice on expiry, refusals and absence of substitute sends, data reads, disclosures and point effects. For mismatches and revocation prove the handler was reached under a valid lease, then contrast a successful new choice.
- **VER-004** — Judgment by the independent reviewer of the delivering change compares host and driver access with CLM-001 and IF-03, IF-10 and IF-17, reruns the overlap and refusal cases offline and compares discovery before and after adding the first registration in `testkit/mod.rs`. Require all earlier tests and this case. Inspect the diff for test-only registration and case files, unchanged recordings and no product changes. Identify any reproduced missing guarantee as unmet, with its evidence and remaining unknowns.

## Governing Values and Decisions — Axiology

- **AX-001** — Prefer less host state and fewer test helpers while retaining independent evidence for every outstanding indication. Engine and host owners decide live resolution and follow guarantees under OQ-007.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-109 SOW-110 OBJ-011 | REQ-001 REQ-002 | AC-001 | VER-001 | Two sent pairs traced from actual dispatch through leased calls to answers and owner targets, with no delivery elsewhere |
| OUT-002 | SOW-109 SOW-112 OBJ-011 | REQ-002 REQ-003 | AC-002 | VER-002 | Original draft objects versus equal-count follow results and failing false matches |
| OUT-002 | SOW-110 SOW-113 OBJ-011 | REQ-001 REQ-003 | AC-003 | VER-003 | Independent expiry, mismatch and withdrawal observations plus successful reselection |
| OUT-002 | SOW-109 SOW-110 OBJ-011 | REQ-004 CLM-001 | AC-004 | VER-004 | Reviewed separation, discovery comparison and bounded conclusions at the exercised head |
