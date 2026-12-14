---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-08-01
package_id: PKG-08
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-124, SOW-125, SOW-126]
package_objective_refs: [OBJ-014]
---

# Scope of Work — DEL-08-01 Saved inputs and handoff

## Purpose and Objective Traceability

Carry OBJ-014 by showing what another harness can establish about a saved
comparison when its sources have changed. Identify the inputs actually
used where evidence permits (SOW-124), leave evidence with the work owner
(SOW-125) and establish access afresh (SOW-126). See the decomposition's
Examination and Integrated Path and `docs/PRD.md` INT-05 and EXP-01.

- **OUT-001** — A runnable reference host that compares two saved revisions using a selected workflow and reopens the separate result in a different harness context.
- **OUT-002** — Change-of-source cases distinguishing independently observed inputs, the present files and gaps in the evidence.

## Deliverable Definition — Ontology

The work owner supplies two distinguishable revisions and retains its result
and any evidence of what it read. A workflow ID names a path. An inspection,
a message sent with that ID and a later read can see three different texts.
Only the driver can see the frames sent to the supplier substitute. A public
host observation must be obtainable without those frames.

- **CLM-001** — DEL-02-01 owns the core public operations, DEL-02-02 the routing index and DEL-04-02 the shared recording suite. The example supplies its own saved samples and driver outside the product. The work owner determines what constitutes a valid comparison.
- **CLM-002** — OQ-006 remains with the Engine and App owners. This example cannot promise cross-application resumption or establish that a real agent used instructions simply because they reached a supplier.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Exercise public workflow discovery, inspection and a message with the selected ID. Compare the instructions sent with independent versions at the same path before inspection, at send and at reopening.
- **REQ-002** — Use both saved revisions. Preserve both originals, inspect the separate result and distinguish the owner's basis from later state and unresolvable inputs.
- **REQ-003** — Reopen using another supported harness with no first conversation, account or grant carried by the reference. Resolve its current capabilities, references and authority before using the work.
- **REQ-004** — This deliverable shall perform no act owned by another deliverable, including changing the core operations (DEL-02-01), routing index (DEL-02-02) or shared recording suite (DEL-04-02), as assigned in CLM-001.

### Acceptance criteria

- **AC-001** — Inspect version A, replace it with B under the same workflow ID and send. The supplier substitute receives B. After replacement with C, a fresh selection yields C. The history path alone establishes none of the earlier text.
- **AC-002** — The owner examines both distinguishable revisions and can reopen a distinct result that reflects their actual differences. The originals remain unchanged by the comparison.
- **AC-003** — When a source changes or becomes unavailable, the example distinguishes the evidence the owner kept from what can be read now. Withhold evidence in a control case. An unresolved input stays unknown even if the same path resolves again.
- **AC-004** — A different harness can use the permitted result in a fresh conversation. Repeating the handoff with access withdrawn or a needed capability unavailable prevents the corresponding use. The reference alone confers neither access nor a session.
- **AC-005** — The example runs offline and preserves discovery of prior registered cases. It adds no Engine history store, durable reference format, change to IF-14, real connection or execution grant.

## Production and Verification Method — Praxeology

Use scratch files and distinguishable content, with a controlled supplier
boundary. Keep the receiving context isolated from the first conversation.
A test observation of prompt contents can detect a false attribution but
cannot supply evidence to the example host. Register after DEL-04-06 in
`testkit/mod.rs`. This handoff does not constrain independent preparation.

For the capability control, use a real difference in Engine's declared
actions relevant to the chosen result use, such as sending the result as
a file attachment. Observe successful delivery on a supporting recipient
and the missing action on another. Hold the result and permissions fixed.
Check actual result use separately from receipt of an attachment path.
A host test flag cannot establish supplier capability. Use no real account.

- **VER-001** — Executable check comparing the public inspection, outbound message captured by the driver, public history ID and fresh selection with independent A, B and C markers. Fail if the ID changes, the driver sees A or C at send, B is absent or the host infers old instructions from the path.
- **VER-002** — Executable check comparing owner read observations and the reopened result with the two initial byte sequences and their independently expected differing values. Vary each input separately. Fail for a skipped or swapped input, zero coverage, a constant answer or a changed original.
- **VER-003** — Executable check. Compare owner evidence with present contents after changing a source, removing it and recreating different contents at the same path. Separately withhold owner evidence while all files remain readable. Reject lost known provenance, attribution of replacement contents to the old result or reconstruction from a path or driver-only observation.
- **VER-004** — Executable check. Observe a completed authorized read and use in a fresh thread on a different harness. Trace result resolution, the recipient's Engine declaration, owner decision, supplier dispatch and effects. Separately remove the result, replace it at the same location, revoke the grant and choose a recipient lacking the required action under an otherwise valid grant. Require observed re-resolution, no substitution of a different result and no corresponding unauthorized supplier dispatch or effect. Seed distinct synthetic first-conversation, session, account and grant markers. Require their presence at origin and absence in the handoff and receiving requests.
- **VER-005** — Executable check requiring every earlier test through DEL-04-06 plus this case in discovery and exercising the handoff without a live supplier. Judgment by the independent reviewer checks the host's public inputs against driver observations and the diff against CLM-001 and CLM-002. Fail for lost coverage, altered shared evidence or a claim that depends on privileged test access.

## Governing Values and Decisions — Axiology

- **AX-001** — Prefer a smaller amount of evidence that the owner must keep, without losing the distinction between known and unknown inputs.
- **AX-002** — Prefer existing public operations and a compact example. Never gain apparent continuity by transferring the first conversation or its authority.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-124 OBJ-014 | REQ-001 CLM-002 | AC-001 | VER-001 | Inspection, send, history and reopen observations at one path |
| OUT-001 | SOW-124 SOW-125 OBJ-014 | REQ-002 | AC-002 | VER-002 | Both read identities, unchanged originals and independently checked result |
| OUT-002 | SOW-124 SOW-125 OBJ-014 | REQ-001 REQ-002 | AC-003 | VER-003 | Changed, missing and unsupported historical inputs separated |
| OUT-002 | SOW-126 OBJ-014 | REQ-003 | AC-004 | VER-004 | Fresh harness and allowed use, then refusal under each independent restriction |
| OUT-001 | SOW-124 SOW-125 SOW-126 OBJ-014 | REQ-004 CLM-001 CLM-002 | AC-005 | VER-005 | Discovery, offline run and review of public versus private observations |
