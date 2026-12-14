---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-06
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-105, SOW-108]
package_objective_refs: [OBJ-004]
---

# Scope of Work — DEL-04-06 Supplier capability comparison

## Purpose and Objective Traceability

A host needs to know which parts of an exchange survive changing harnesses.
For OBJ-004, compare one operation at one message boundary across the three
Tested Versions. The host should be able to discover the difference before
asking for a fork (SOW-105) and judge what each route preserves (SOW-108).
This supplies the supplier evidence for DEL-09-01's separate comparison of
read routes. For the combined objective, read the fork results alongside
the existing queued-send replay and DEL-09-01's observations of continued
availability after substitution. The fork case runs independently.
See the decomposition's Examination and Integrated Path and
`docs/PRD.md` §§3–5, INT-01 and OQ-009.

- **OUT-001** — A runnable typed comparison of declared support, actual dispatch, resulting history and qualifications, using existing recordings.

## Deliverable Definition — Ontology

The cut is through the first of two completed turns with distinguishable
answers. The source, the new thread and a continuation on the new thread
must be distinguishable. A host observes offers through the snapshot and
uses the public Rust API. Only the test driver may inspect supplier traffic.

- **CLM-001** — DEL-02-03 owns capability admission. DEL-04-02 owns the shared replay suite and DEL-04-05 owns native fork behavior. DEL-09-01 owns the substitution example. This comparison consumes existing evidence and supplies the fork comparison independently of the later substitution case.
- **CLM-002** — A replay tests the recorded exchange. It cannot verify a new supplier action, qualify another version or decide equivalence for OQ-009.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Compare the same public fork request and pre-request declaration for every harness against independent Tested Version evidence. Preserve distinctions in when a fork becomes a supplier session.
- **REQ-002** — Check the retained context and the original thread independently. Exercise refusal without dispatch and continued use of an unrelated supported action.
- **REQ-003** — This deliverable shall perform no act owned by another deliverable, including admission (DEL-02-03), shared replay (DEL-04-02), native fork behavior (DEL-04-05) or read substitution (DEL-09-01), as bounded by CLM-001.

### Acceptance criteria

- **AC-001** — The comparison accounts once for each of Codex, Claude Code and Antigravity. At the recorded versions the first two offer fork and the third does not. The observed snapshot and attempted operation are both checked, including the negative case.
- **AC-002** — On both supporting harnesses the new thread identifies its source, contains the first answer and excludes the second. A continuation reaches the fork alone. The source still contains both original answers. The comparison distinguishes Claude Code's deferred supplier fork from Engine's thread creation.
- **AC-003** — Antigravity returns the typed unsupported fork result with no outbound fork request or new thread. A supported operation on the original thread still succeeds.
- **AC-004** — The case is discovered alongside the earlier registration and runs offline. Its evidence distinguishes public results from driver observations. Existing recordings, supplier versions, shipped behavior, IF-14 and checks are unchanged.

## Production and Verification Method — Praxeology

Use the same cut regardless of the declaration. The expected population
comes from the PRD and supplier contracts, never from a list of successful
forks. Compare the result with what the original thread actually held.
The case author registers the comparison in `testkit/mod.rs` after DEL-08-02.

- **VER-001** — Comparison with a named reference (`docs/harnesses.md`, Reference versions and Fork and subagents, and `crates/engine/fixtures/conformance/recorded/{codex,claudeCode,antigravity}/fork.ndjson`). Compare the three observed offers before dispatch and recording identities with those references. Reject a missing, duplicated or mismatched harness even if offer and outcome agree.
- **VER-002** — Executable check observing the public fork result, source relation, both histories and continuation against independently distinguishable first, second and follow-up answers. For Claude Code, observe immediately after fork and before any fork read or send that no new supplier session started. A read can itself open a session. Compare traffic through first use with the recorded path. A full-history copy, empty fork, source mutation or claim of an immediate Claude supplier session fails.
- **VER-003** — Executable check. Observe the unsupported result, unchanged thread set, no outbound fork and continued public use of the source. In a second run of the unchanged Antigravity recording, repeat the unsupported fork between the two prompts and verify no fork dispatch. Require the same stand-in to receive the second public send and return the recorded answer on the source. A cached read, supplier-side failure, restart or error code alone cannot prove local refusal with a working route.
- **VER-004** — Executable check comparing discovered test names before and after registration and running the new case without a supplier executable. Judgment by the independent reviewer of the delivering change checks the diff and observation sources against CLM-001 and CLM-002. Fail a lost earlier case, altered recording, private host shortcut or claim beyond replay.

## Governing Values and Decisions — Axiology

- **AX-001** — Prefer fewer assumptions a host must make, measured by which outcomes it can predict from public declarations. Never conceal a refusal or a qualification to make the harnesses appear equal.
- **AX-002** — Prefer reusing the recorded evidence and a small case over duplicating the runner. Preserve independent expectations for every harness.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-105 OBJ-004 | REQ-001 | AC-001 | VER-001 | Version and observed declaration for all three harnesses |
| OUT-001 | SOW-105 SOW-108 OBJ-004 | REQ-001 REQ-002 | AC-002 | VER-002 | Actual cut, distinct continuation, original history and deferred behavior |
| OUT-001 | SOW-105 SOW-108 OBJ-004 | REQ-002 | AC-003 | VER-003 | Local refusal with no dispatch, followed by a working source operation |
| OUT-001 | SOW-105 SOW-108 OBJ-004 | REQ-003 CLM-001 CLM-002 | AC-004 | VER-004 | Test discovery, offline run and comparison against the allowed boundary |
