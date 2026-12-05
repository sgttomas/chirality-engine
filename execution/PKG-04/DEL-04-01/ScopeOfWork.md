---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-01
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-045]
package_objective_refs: [OBJ-009]
---

# Scope of Work — DEL-04-01 Codex Tested Version 0.174.0

## Purpose and Objective Traceability

Engine tests are worth what the supplier data under them is worth. The Codex
data the engine is tested on today was taken at `0.171.0`, while the
supplier facts every later `v0.5.0` Deliverable relies on (MCP wiring on start,
resume and fork, per-tool approval, subagent inheritance) were observed at
`0.174.0`. This deliverable moves Codex's Tested Version to `0.174.0`, so the
engine is built and tested against the release it will be asked to speak to,
and everything recorded about Codex agrees with that release before the
restructure begins.

It serves SOW-045 under OBJ-009 (`execution/_Decomposition/DECOMPOSITION.md`
§3 Test fidelity, §4, §8 phase 1). `PKG-04` answers for each harness's Tested
Version (`MOD-06`).

- **OUT-001** — Codex protocol types regenerated from the unmodified `0.174.0` app-server with the supplier's own schema generator.
- **OUT-002** — Every recorded Codex transcript and fixture, under `crates/engine/fixtures/codex` and `crates/embedded/fixtures/codex`, re-recorded from the unmodified `0.174.0` app-server against a local stub model with a scratch Codex home.
- **OUT-003** — `IF-09` at `0.174.0`: the Codex Minimum Version in managed installs, the Codex row of `docs/harnesses.md` §Reference versions, and the `IF-09` row of the live `execution/PRODUCT_STRUCTURE.md` all name `0.174.0`.

## Deliverable Definition — Ontology

**Terms.**

- *Tested Version.* The supplier release that offline test fixtures and recorded transcripts are taken at (Vocabulary Map). For Codex it is also the release the protocol types are generated from.
- *Minimum Version.* The oldest Codex release a managed install accepts for launch.
- *Recorded Codex data.* Every file under `crates/engine/fixtures/codex` and `crates/embedded/fixtures/codex`, and the generated Codex protocol types.
- *Wire difference.* A method, field, notification or ordering in which `0.174.0` differs from `0.171.0` on the app-server's JSON-RPC.

**Boundary.**

- **CLM-001** — The Minimum and Tested Version model for every harness, and removing "pin" as a user-facing idea from documents and code, are `DEL-03-01`'s. Recording Claude Code and Antigravity frames and the shared conformance scenarios are `DEL-04-02`'s. Moving the Codex session beneath the harness ports is `DEL-04-03`'s. Moving Codex application tools from `dynamicTools` to MCP is `DEL-05-02`'s. This deliverable changes Codex's Tested Version and Minimum Version and what follows from them, and no behaviour the `0.174.0` wire does not require.
- **CLM-002** — Obtaining the `0.174.0` release for recording is the owner's to approve under the `AGENTS.md` download rule, naming the file, source and size. No binary, Codex home, session record or credential is committed.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The Codex protocol types are generated from the unmodified `0.174.0` app-server by its own schema generator, and the committed types equal a fresh generation, with no hand edit.
- **REQ-002** — Every file of recorded Codex data present at the base commit is either re-recorded from `0.174.0` or removed with the wire difference that makes it obsolete named; no file taken at `0.171.0` remains.
- **REQ-003** — Recording runs the unmodified `0.174.0` app-server against a local stub model with a scratch Codex home, never `~/.codex` and never a signed-in account.
- **REQ-004** — Every recorded Codex test, in the engine and in the embedded engine, passes on the re-recorded data. A test's expected values change only where a wire difference requires it, and each such change names that difference.
- **REQ-005** — The engine speaks only what `0.174.0` offers (`IF-09` `MustHold`): every request, method and field it sends to Codex is in the regenerated schema. Application tools and the `chirality` namespace stay on `dynamicTools`, which `0.174.0` accepts.
- **REQ-006** — The Codex Minimum Version is `0.174.0`, so a managed install refuses an older Codex for launch, and the engine never speaks the `0.174.0` protocol to a release it was not tested on.
- **REQ-007** — The Codex row of `docs/harnesses.md` §Reference versions names `0.174.0` with its release tag, macOS package and published digest, and the live `IF-09` row is defined by `external:codex-0.174.0`.
- **REQ-008** — This deliverable shall perform no act owned by another deliverable: the version model for every harness and the removal of "pin" wording (`DEL-03-01`), Claude Code and Antigravity recordings and the conformance scenarios (`DEL-04-02`), the Codex adapter move (`DEL-04-03`), and moving Codex application tools onto MCP (`DEL-05-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the head commit, the committed Codex protocol types are byte-identical to a fresh generation from the `0.174.0` app-server.
- **AC-002** — Every recorded Codex file at the base commit is accounted for at the head commit as re-recorded at `0.174.0` or removed with its named wire difference, and wherever a recording holds the version the app-server reported, it is `0.174.0`.
- **AC-003** — `cargo test --workspace --locked` passes at the head commit, including every test that reads recorded Codex data.
- **AC-004** — Every changed expected value in a Codex test names the wire difference that requires it, and no assertion is removed or loosened without one.
- **AC-005** — A managed Codex install below `0.174.0` is refused for launch with a typed error, and `0.174.0` launches.
- **AC-006** — `docs/harnesses.md` §Reference versions and the live `IF-09` row both name `0.174.0`, and its digest equals the one the Codex release channel publishes.
- **AC-007** — The delivering diff contains no binary, Codex home, session record or credential, and no change owned by another deliverable in CLM-001.

## Production and Verification Method — Praxeology

**Method choices.**

- Record with the existing testkit recorders against the local stub model, so the recording path is the one later Deliverables re-run when a Tested Version moves.
- Regenerate types with the supplier's generator rather than editing them, so the types follow the release and not the engine's expectation.
- Re-record every file in one change, so no test runs on a mixture of `0.171.0` and `0.174.0` data.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference: the schema output of the unmodified `0.174.0` app-server, regenerated by the reviewer at the reviewed commit; a hand-edited or stale type file differs byte for byte.
- **VER-002** — AC-002, judgment by the independent reviewer: reads the list of recorded Codex files at the base and head commits and the version each head file records; a file left from `0.171.0`, or removed without a named wire difference, fails.
- **VER-003** — AC-003, executable check: observes the workspace test result at the head commit; a wire handler that does not accept a `0.174.0` frame fails the recorded test that replays it.
- **VER-004** — AC-004, judgment by the independent reviewer: reads each changed expected value in the diff against the named wire difference; an expectation changed only to make a test pass, with no difference named, fails.
- **VER-005** — AC-005, executable check: observes the managed-install launch result for a release record below `0.174.0` and for `0.174.0`; a Minimum Version left at `0.171.0` launches the older release.
- **VER-006** — AC-006, comparison with a named reference: the digest published on Codex's official release channel for the `0.174.0` macOS package; a wrong or copied digest differs.
- **VER-007** — AC-007, executable check plus judgment by the independent reviewer: the safety scan observes forbidden files and secrets in the diff, and the reviewer reads the diff against CLM-001; a committed Codex home, or an edit to the Claude Code or Antigravity adapters, fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Tests agree with the supplier.* Better is more of the engine's Codex tests resting on data the Tested Version itself produced; the target is all of it. This is never bought by loosening an assertion or editing recorded data by hand.
- **AX-002** — *Smallest move.* Better is a diff that changes only what the `0.174.0` wire requires. This is never bought by keeping `0.171.0` data or a second protocol version alongside.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-045 OBJ-009 | REQ-001 REQ-005 | AC-001 | VER-001 | Fresh generation at `0.174.0` equals the committed types |
| OUT-002 | SOW-045 OBJ-009 | REQ-002 REQ-003 | AC-002 | VER-002 | Base and head file lists with each head file's recorded version |
| OUT-002 | SOW-045 OBJ-009 | REQ-004 REQ-005 | AC-003 | VER-003 | Passing workspace test run at the head commit |
| OUT-002 | SOW-045 OBJ-009 | REQ-004 | AC-004 | VER-004 | Each changed expectation paired with its wire difference |
| OUT-003 | SOW-045 OBJ-009 | REQ-006 | AC-005 | VER-005 | Launch refused below `0.174.0` and allowed at it |
| OUT-003 | SOW-045 OBJ-009 | REQ-007 | AC-006 | VER-006 | Documented digest equals the channel's published digest |
| OUT-002 | SOW-045 OBJ-009 | REQ-003 REQ-008 CLM-001 CLM-002 | AC-007 | VER-007 | Safety scan pass and the diff read against CLM-001 |
