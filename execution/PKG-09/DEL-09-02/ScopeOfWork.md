---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-09-02
package_id: PKG-09
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-114, SOW-116, SOW-117]
package_objective_refs: [OBJ-012]
---

# Scope of Work — DEL-09-02 Conditional action and effect

## Purpose and Objective Traceability

Can two hosts offer the same change without losing the chosen draft or
writing against obsolete rules? Compare the report with what actually
changed, even when the reply goes missing. This supplies the operation and
baseline effects for DEL-09-03's OBJ-012 comparison with DEL-09-01 and
DEL-09-04 (PRD §§2–5, INT-03, EXP-02, PRD/REQ-008 and PRD/REQ-018).

- **OUT-001** — A local operation example shared across two host contexts, with one owner rule, identifiable work and independently observable effects.
- **OUT-002** — Controlled interleaving tests of application, refusal, proposal and loss of confirmation.

## Deliverable Definition — Ontology

The synthetic owner distinguishes a working draft from its saved counterpart
even when their summary values coincide. A change affects several specified
objects together. The draft and a contributing rule pack can change
separately. The owner identifies each operation independently of a bridge
invocation. An attempt reaches execution. A proposal alone authorizes no
attempt.

- **CLM-001** — `DEL-08-02` owns the indication and conversation association. `DEL-09-01` owns the reusable connection and substitution cases. `DEL-05-01` owns bridge admission. `DEL-09-03` owns cancellation and retry comparisons. `DEL-09-04` owns control parity.
- **CLM-002** — Hosts authorize callers. The program determines valid changes and what it can enforce at application. Engine and host owners decide live protection under OQ-007. Engine's owner and consuming applications decide connector support under OQ-012.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Reuse the connection and access cases in both hosts. For a standard conversation carry an opaque indication in existing message text through public `Engine::send` and the real leased bridge to the configured `AppTools` handler. Resolve the host, project, thread and work binding against the actual caller and current grants.
- **REQ-002** — Carry the intended objects, draft identity and applicable draft and rule conditions into one owner decision. Only a matching, still authorized change may take effect, in full, when the owner can enforce those conditions at application.
- **REQ-003** — Without that protection, limit the result to a separate proposal or copy. Declining leaves the source and intervening manual work intact.
- **REQ-004** — Distinguish proposal, attempt, application, refusal, confirmed failure and uncertainty. Keep owner identity, state and a controllable interval between admission and reply available independently of the reply.
- **REQ-005** — This deliverable shall perform no act owned by another deliverable in CLM-001, including redefining the association (`DEL-08-02`), substitution (`DEL-09-01`), bridge admission (`DEL-05-01`), recovery (`DEL-09-03`) or control parity (`DEL-09-04`). Preserve earlier tests and all product boundaries.

### Acceptance criteria

- **AC-001** — Both hosts reach one reusable owner rule through the same connection under their own authority. With two indications outstanding in one thread and focus moved, each valid return resolves only its original draft and objects. A mismatched host, expired reference or forbidden target produces no write. A real admitted tool call carries the expected project, thread and active turn. When several unanswered requests could authorize the same operation on that turn, a supplied reference alone cannot authorize a source change.
- **AC-002** — In each context a matching protected request changes exactly the intended draft objects once. In separate runs after the last read, changing only the rule pack, changing only a contributing draft input, withdrawing only host permission or withdrawing only program permission refuses the entire change. No partial or collateral writes occur.
- **AC-003** — The same request with enforcement unavailable yields only a distinct proposal or copy, even after a fresh read. Decline after a manual edit preserves that edit and all other source values. No execution or additional calculation follows from proposing or declining.
- **AC-004** — Reports identify the work, stage, draft basis and scope of effect. Confirmed execution failure differs from refusal before execution. The controlled owner exposes independently inspectable operations by ID, including concurrent pending work retained after handler drop. Consumers can pause after admission and exercise supported or unsupported cancellation by owner ID. With confirmation withheld even after application, the caller reports uncertainty.
- **AC-005** — The new tests run locally in isolation and remain discoverable with all predecessors. Only this case and its registration change. The comparison identifies Engine's contribution, host and owner responsibilities, and guarantees still unestablished.

## Production and Verification Method — Praxeology

Use synthetic work in `testkit/conditional_action.rs` and its local helpers. The host uses only
the public Engine surface. Keep the binding local and send neither a grant
nor a new message field. The enclosing test alone sets up the scripted
supplier, drives MCP traffic and controls interleavings. Observe actual
delivery and `ToolCall` context. Send may steer or queue and returns no turn
ID. Arrange explicit pauses at owner admission, final read, application and
reply where needed. Derive expected changes from independently seeded
objects and values before running the operation. Inspect owner mutations as
well as final state to catch a write followed by restoration.

- **VER-001** — Executable check. Pair delivery and real handler context with owner targets in both hosts. Return the earlier indication after the second. Use distinct nonempty sets and saved and draft alternatives with equal summaries but different underlying inputs. Check actual input identities. Under a valid lease isolate host, project and thread mismatches as in DEL-08-02/VER-003, then expiry and a forbidden object. Require handler entry and no unauthorized mutation. Steer two write requests into one turn and substitute each valid reference for the other while all owner conditions match. Require refusal or a separate proposal and zero writes. Repeat between steer acknowledgement and the message event on first dispatch and on resending an unanswered request from an earlier turn, after one binding expires and while a first admission still awaits a reply. A separate host decision naming the exact plan may authorize that plan alone. For comparison, exercise a single write request alongside a read, and a second write queued behind the first and delivered in its own turn.
- **VER-002** — Executable check. Run the matching case and each single change in AC-002 per host. Observe the change between final read and application with other inputs fixed. Require refusal at the relevant decision, never a skipped call or transport failure. Compare the complete owner mutation sequence, exact inputs, draft, saved and unrelated objects with the expected edits or state after interference. Exchange values between contributing rows while holding the total fixed. A matching summary cannot excuse a wrong input, value or count.
- **VER-003** — Executable check. Disable write-time enforcement on an otherwise successful case. Make a fresh matching read immediately before the request. Verify a separate proposal or copy from the intended draft inputs. Insert a manual change and decline. Check independent owner history during proposal, decline and after pending work drains for intact source and manual edits, zero executions and zero calculations.
- **VER-004** — Executable check. Match proposal, refusal, attempted failure and success to owner IDs, admission and execution counts, writes, draft basis and affected objects. Pause two admitted operations before effect. Observe both waiting handlers drop, then inspect both pending IDs independently and check the available cancellation modes. In a separate run let the change take effect but withhold confirmation. Derive the caller's report from the actual bridge reply or its loss, never a scripted verdict, private owner state or success bit alone. Require uncertainty despite an independently observed effect.
- **VER-005** — Judgment by the independent reviewer of the delivering change compares the diff with CLM-001, CLM-002 and IF-03, IF-10 and IF-17, checks both hosts reuse the same rule and the test listing includes the predecessor listing plus this case, runs the controlled changes and checks the stated limits against observed calls and effects.

## Governing Values and Decisions — Axiology

Prefer fewer distinct implementations by sharing the owner rule across
hosts. Keep the expected effects independent of that rule. A reproduced gap
may complete the comparison while the guarantee remains unmet. A synthetic
owner and scripted supplier establish no real program or live supplier
behavior.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-114 SOW-116 OBJ-012 | REQ-001 | AC-001 | VER-001 | Paired references, actual callers, resolved objects and rejected bindings in both hosts |
| OUT-002 | SOW-114 SOW-116 OBJ-012 | REQ-002 | AC-002 | VER-002 | Full expected write and four isolated refusals with ordered owner observations per host |
| OUT-002 | SOW-116 SOW-117 OBJ-012 | REQ-003 | AC-003 | VER-003 | Separate result and intact manually edited source with zero executions |
| OUT-001 | SOW-117 OBJ-012 | REQ-004 | AC-004 | VER-004 | Qualified reports, actual bridge responses or loss, and independently inspectable pending operations |
| OUT-002 | SOW-114 SOW-116 SOW-117 OBJ-012 | REQ-005 CLM-001 CLM-002 | AC-005 | VER-005 | Reviewed test-only diff, complete discovery, local runs and remaining limits |
