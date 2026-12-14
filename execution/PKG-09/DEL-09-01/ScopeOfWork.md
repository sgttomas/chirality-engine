---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-09-01
package_id: PKG-09
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-106, SOW-107, SOW-108, SOW-114, SOW-121]
package_objective_refs: [OBJ-004, OBJ-012]
---

# Scope of Work — DEL-09-01 Connection capability and substitution

## Purpose and Objective Traceability

Can two hosts reuse one connection and replace just the read while keeping
the same work, access limits and ability to point back? Compare the part
each route can supply (OBJ-004) and what the host can actually prevent
and verify at the owner (OBJ-012). See `docs/PRD.md` §§2–5, INT-01,
INT-03 and EXP-02, and the decomposition's Substitution before writes.

- **OUT-001** — A reusable local test connection with two host contexts, independent grants, owner observations and its own forbidden-write probe (SOW-107, SOW-114, SOW-121).
- **OUT-002** — Differential Rust cases for two read implementations, separate highlighting, capability loss and recovery (SOW-106, SOW-107, SOW-108).

## Deliverable Definition — Ontology

An offer is what a harness declares or an endpoint lists. Availability is
what the connection can do now. Admission additionally requires the
current host and owning program to permit that operation on that object.
A substitution changes only the read route. A reopen resumes use under
the same configuration. Rebuilding with a changed catalog is a separate
host action.

- **CLM-001** — `DEL-08-02` owns the work owner and indication. `DEL-04-06` owns the supplier fork comparison. `DEL-05-01` owns leased bridge admission. `DEL-09-02` owns conditional application and effect. This case supplies the shared connection and access cases for that later use.
- **CLM-002** — The host constrains independent access paths. The program defines valid targets and effects. Engine and host owners decide live capability loss under OQ-007. Engine's owner and consumers decide equivalence or retirement under OQ-009 and maintained connections under OQ-012.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Reuse one connection from two distinct hosts. Retain each host's conversation and fixed work binding, current grants and separately available point-back across read substitution. Recheck host and owner limits at use.
- **REQ-002** — Compare both reads against independent owner evidence for the same use, including an unavailable target, refusal and recovery. A local substitute establishes no supplier capability.
- **REQ-003** — Attempt the same forbidden write in each host before and after substitution. Identify what each route can change and which independent paths remain reachable.
- **REQ-004** — Withdraw highlighting independently. Observe actual discovery and handler decisions separately while connected, after disconnect and after reopening. Preserve the supported read.
- **REQ-005** — This case shall perform no act owned by another deliverable under CLM-001, including replacing the indication (`DEL-08-02`), supplier comparison (`DEL-04-06`), bridge admission (`DEL-05-01`) or implementing conditional application (`DEL-09-02`).

### Acceptance criteria

- **AC-001** — Both hosts use the same local connection under distinct grants. In each host both routes actually read the intended nonempty draft objects and return the exact unsaved values. The same independent highlight operation points back to them. A foreign binding and an out-of-grant object are refused without disclosure or effect, including when the other host has access.
- **AC-002** — On each route isolate host denial, owner denial and target unavailability. Observe what is refused and what can be recovered after the target returns and authority is checked afresh. The comparison identifies any difference in coverage, basis, access or recovery even if the answers agree.
- **AC-003** — All four forbidden-write attempts reach the relevant authorization decision for the same readable target and proposed change. Each is refused with zero owner mutations and unchanged state. No read grant extends write access.
- **AC-004** — After successful highlighting, disconnect that capability and invoke its stale catalog entry under a valid lease. The handler refuses without pointing while the alternative read still works. After an actual reopen under unchanged configuration, compare listing, invocation and effect again. Reopening alone restores no authority.
- **AC-005** — The comparison distinguishes supplier evidence, local substitutions, connection availability, host work and limits of mediation. It identifies any independent write paths and remaining unknowns. The reusable access cases run offline and preserve prior test discovery.

## Production and Verification Method — Praxeology

Use the DEL-08-02 owner and binding through public standard Engine operations,
including `Engine::send` and `AppTools`. Match the caller project, thread
and turn to the observed delivery and check the host binding and current
grants before resolution. A send can steer or queue and supplies no turn
ID. The enclosing driver alone scripts supplier traffic and examines the
leased IF-10 endpoint. Use distinct local read implementations.
DEL-04-06's fork evidence illustrates a verified supplier difference and
supplies no evidence of a native selection read.

Catalog encoding occurs at endpoint startup. Codex can share a process
endpoint across threads. A native session can start another endpoint with
the same configuration. Identify which occurred. If also testing a revised
catalog, account separately for the new Engine configuration and host cost.

- **VER-001** — Executable check. Enumerate both hosts and both routes. Under real leases trace each dispatch, caller, binding, owner read, reply and highlight. Compare identities, counts and draft values against independent owner state including distinct saved values. Reject empty, partial, duplicate or equal-count wrong sets. On each route isolate host, project and thread mismatches as in DEL-08-02/VER-003, then a forbidden object. Require handler entry but no protected read, disclosure or effect.
- **VER-002** — Executable check. On each working route in each host, isolate host denial, owner denial and target loss. Observe actual decisions, data and owner access. Restore the target while denied, then restore permission and check recovered objects and basis or identify the gap. With identical answers, separately falsify coverage, basis, access and recovery observations. Require the same comparator to flag each difference against independent owner evidence and preserve unknowns.
- **VER-003** — Executable check. For each read route send the same synthetic write through both hosts' active leased handlers. Grant write access to one host alone, then reverse the grants. Disable execution for the permitted probes. Trace real caller fields and decisions on the common readable target. Require four scoped refusals, corresponding admissions and continued reads. Compare full state and owner mutation history. Reject detached checks, endpoint-wide grants, constant denial and any transient or collateral write.
- **VER-004** — Executable check captures actual tools/list and tools/call results, handler entries and independent view changes before and after disconnect and again after observed session or thread resume. Use fresh request IDs, a live caller and a distinguishable highlight target. Require handler refusal wherever the stale offer remains, zero new highlighting and continued successful reads both before and after reopening. Distinguish any absent offer from a handler decision and reject transport or lease failure as evidence of domain denial.
- **VER-005** — Judgment by the independent reviewer reruns the substitution, write and disconnect controls, checks discovery against the registration through DEL-08-03 plus this case and compares the test-only diff and observations with CLM-001 and CLM-002. Check that both hosts use the same connection, the host relies only on public operations and recordings remain unchanged. Trace each host's remaining work and each reachable write path, including any route outside the bridge. Reject exclusive-control claims without constraints on all such paths, or replacement claims based on fork replay or identical answers alone.

## Governing Values and Decisions — Axiology

- **AX-001** — Prefer less host-specific code and retain the existing route when equally effective. Never trade away object coverage, authority or recovery for reuse. A reproduced shortfall can complete the comparison while leaving the guarantee unmet.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-107 SOW-114 OBJ-004 OBJ-012 | REQ-001 | AC-001 | VER-001 | Both hosts and routes exercised against owner identities, values, view effects and forbidden objects |
| OUT-002 | SOW-106 SOW-108 OBJ-004 | REQ-001 REQ-002 | AC-002 | VER-002 | Independent restrictions and recovery traces with per-route differences |
| OUT-001 | SOW-107 SOW-114 SOW-121 OBJ-004 OBJ-012 | REQ-003 | AC-003 | VER-003 | Four actual refusals, complete state comparisons and no mutations |
| OUT-002 | SOW-106 SOW-107 OBJ-004 | REQ-004 | AC-004 | VER-004 | Offers, decisions and effects at each stage with a surviving read |
| OUT-002 | SOW-108 SOW-121 OBJ-004 OBJ-012 | REQ-002 REQ-003 REQ-005 CLM-001 CLM-002 | AC-005 | VER-005 | Reviewed mediation limits, residual host work, evidence sources and preserved discovery |
