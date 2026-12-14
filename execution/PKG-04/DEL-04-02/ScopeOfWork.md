---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-02
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-024, SOW-044, SOW-045, SOW-073, SOW-083, SOW-103, SOW-104]
package_objective_refs: [OBJ-005, OBJ-008, OBJ-009]
---

# Scope of Work — DEL-04-02 Shared Adapter Conformance Suite and Replay

## Purpose and Objective Traceability

Harnesses are equal only if the same things are shown to work on each of
them, against what each supplier really sends. Today Codex is tested on
recorded transcripts while Claude Code and Antigravity are exercised only by
live runs, so a pull request cannot show that a change kept every harness
working. This deliverable gives the engine one set of scenarios that runs
unchanged on each harness's real runtime, records what each supplier sent,
and replays those recordings in every pull request, so that every later
`v0.5.0` change, the coupled core first, is held to all three harnesses at
once. It also writes the interface's replay data from those recordings and
checks it stays current, and shows that the engine reads and keeps no
credential while doing so.

It serves SOW-044 under OBJ-009 and SOW-024 under OBJ-005
(`execution/_Decomposition/DECOMPOSITION.md` §3 Test fidelity and Managed
harnesses, §4, §14). The suite is also the instrument by which §14 checks that
harnesses are equal.

- **OUT-001** — A conformance suite: one file per scenario, read from one folder by one runner, each scenario driving the engine through its public Rust API and run unchanged against Codex, Claude Code and Antigravity.
- **OUT-002** — Recorded supplier frames for every scenario on every harness, taken from each harness's real runtime at its Tested Version against a local stub model with scratch profiles, and replayed in pull requests through `MOD-09`'s frame transport seam.
- **OUT-003** — Replay data for every harness in `packages/ui/src/testing/engine-data`, written by the engine's export from the recorded frames, and the `interface_data` comparison extended to every harness.
- **OUT-004** — A credential check in the suite showing the engine reads and stores no supplier credential on any harness.

## Deliverable Definition — Ontology

**Terms.**

- *Scenario.* One file describing a sequence of public API calls and the observable results expected after each, with no harness named in it.
- *Live run.* A scenario run against a harness's real runtime at its Tested Version (Codex `0.174.0`, Claude Code `2.1.337`, Antigravity `1.5.22`), a local loopback stub model speaking that supplier's model API, and a scratch supplier profile. Live runs are local and at release, never in the pull request gate.
- *Recorded frames.* The supplier-side frames of a live run, kept per harness and scenario as reference data outside the product partition.
- *Replay.* A scenario run with recorded frames fed through the frame transport seam in place of a supplier process; the same expectations apply.
- *Replay data.* The engine data the interface's tests replay, produced by the engine's export from recorded frames through the current adapters.
- *Shared baseline.* The scenarios every harness can already run: start a thread and send, pick a workflow into a message, change model and settings, answer an approval, answer a question, Stop a running turn, continue a conversation from supplier history after the engine restarts, and a harness whose start fails (signed out or absent) leaving the others working.

**Boundary.**

- **CLM-001** — The frame transport seam replay runs through is `DEL-03-03`'s. Re-recording the existing Codex transcripts at `0.174.0` is `DEL-04-01`'s. Capability flags, which let a scenario apply only where a harness declares a capability, are `DEL-02-03`'s. Re-capturing frames when a later change alters what a supplier is sent is the changing Deliverable's, named in its scope (`DEL-05-02`, `DEL-06-01`). Interface tests that read the replay data for lifecycle and capability are `DEL-07-02`'s and `DEL-07-03`'s. Keeping the comparison passing at each later change is `PKG-02`'s, as integration owner.
- **CLM-002** — Live runs need no sign-in: they run against a local stub model. A step that needs the owner's own sign-in is recorded as such and run by the owner at release.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Each scenario is one file in one folder that the runner reads whole, so a later Deliverable adds a scenario without editing the runner or another scenario.
- **REQ-002** — A scenario reaches the engine only through its public Rust API and names no harness, so the same file runs on every harness and survives the coupled core's move unchanged.
- **REQ-003** — The initial set covers the shared baseline on each of the three harnesses. A scenario that depends on a capability not every harness offers is added with the Deliverable that declares that capability.
- **REQ-004** — A live run starts the harness's real runtime at its Tested Version, unmodified, against a local loopback stub model and a scratch profile; it never uses the person's own profile or `~/.codex`, and never signs in.
- **REQ-005** — Every scenario has recorded frames for every harness, and in pull requests every scenario replays on every harness through the frame transport seam and meets the same expectations as its live run.
- **REQ-006** — Replay data for each harness is written only by the engine's export from that harness's recorded frames, and `interface_data` fails when any committed replay data differs from what the current adapters produce from the recorded frames, for every harness.
- **REQ-007** — The engine never enters, reads or stores a supplier credential (`PRD/REQ-005`). On each harness, a scenario run with credential values planted in the scratch profile finds none of them in the engine's events, snapshot, replay data, logs or state directory.
- **REQ-008** — Recorded frames, replay data and scratch profiles hold no credential, Codex home or session record of a real account.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: the frame transport seam (`DEL-03-03`), re-recording the existing Codex transcripts (`DEL-04-01`), capability flags (`DEL-02-03`), later re-captures (`DEL-05-02`, `DEL-06-01`) and interface tests on the replay data (`DEL-07-02`, `DEL-07-03`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — Every shared-baseline scenario passes in a live run on Codex `0.174.0`, Claude Code `2.1.337` and Antigravity `1.5.22`, with the same scenario files and no per-harness branch in them.
- **AC-002** — In replay, every scenario passes on all three harnesses with no supplier process started, inside the existing Rust tests of the pull request gate.
- **AC-003** — A scenario file added to the folder runs on all three harnesses with no other file changed.
- **AC-004** — Changing an adapter so that its output from the recorded frames differs from the committed replay data makes `interface_data` fail for that harness, on each of the three; with current data it passes.
- **AC-005** — With synthetic credential fixture files planted in each harness's scratch profile, an engine-attributed file-access observation distinguishes engine access from supplier access and records zero reads by the engine process, and no planted value appears in any engine output or file the run writes.
- **AC-006** — The suite's population covers the shared baseline: each baseline behaviour named in the Ontology maps to at least one scenario that passes on every harness.
- **AC-007** — The delivering diff contains no credential, real-account profile, Codex home or session record, and no change owned by another deliverable in CLM-001.

## Production and Verification Method — Praxeology

**Method choices.**

- Replay runs as ordinary Rust tests, so the existing gate carries it with no new step.
- The runner reads scenario files and holds no list of scenarios, so adding one edits no shared file.
- Stub models extend the existing loopback models in the engine's testkit, one per supplier model API.
- Credential isolation is checked both directly — by an engine-attributed file-access observation against a synthetic scratch credential fixture that distinguishes engine-process opens from supplier-process opens — and by an output disclosure scan searching every engine output and written file for the planted values.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check: observes each scenario's expectations in live runs on the three real runtimes, run by the author and by each reviewer locally; a scenario that holds on one harness and not another fails on that harness.
- **VER-002** — AC-002, executable check: observes the replay test result at the head commit with no supplier executable present; a scenario that needs a live process, or an adapter that cannot take recorded frames, fails.
- **VER-003** — AC-003, executable check: observes the runner's result after a synthetic scenario file is added to a scratch copy; a runner holding its own scenario list does not run it.
- **VER-004** — AC-004, executable check: observes `interface_data` on a scratch copy where one adapter's output is altered, once per harness; a comparison that skips a harness passes when it should fail.
- **VER-005** — AC-005, executable check: runs an engine-attributed file-access observation against a synthetic scratch credential fixture per harness (distinguishing engine-process access from supplier-process access) and searches every engine output and written file of each harness's run for the planted values; an engine that reads and discards a credential file, or copies a supplier credential anywhere it writes, fails.
- **VER-006** — AC-006, judgment by the independent reviewer: reads the scenario files against the shared baseline in the Ontology and the live tests in `docs/harnesses.md`; a baseline behaviour with no scenario, or a scenario skipped on one harness, fails.
- **VER-007** — AC-007, executable check plus judgment by the independent reviewer: the safety scan observes forbidden files and secrets in the diff, and the reviewer reads the diff against CLM-001; a committed real profile, or a change to the frame transport seam, fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *One suite, every harness.* Better is more of the engine's behaviour held by scenarios that run unchanged on all three harnesses; the target is the whole shared baseline. This is never bought by a scenario that branches on its harness or a harness that skips a scenario it can run.
- **AX-002** — *Fast pull requests on real data.* Better is pull request time spent on replay of real supplier frames rather than on live runs or hand-made frames. This is never bought by replay data or frames written by hand.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-044 OBJ-009 | REQ-002 REQ-003 REQ-004 CLM-002 | AC-001 | VER-001 | Live-run results per harness for every scenario, at the head commit |
| OUT-002 | SOW-044 OBJ-009 | REQ-005 | AC-002 | VER-002 | Replay test pass with no supplier executable present |
| OUT-001 | SOW-044 OBJ-009 | REQ-001 | AC-003 | VER-003 | A synthetic scenario runs on all three with no other edit |
| OUT-003 | SOW-044 OBJ-009 | REQ-006 | AC-004 | VER-004 | `interface_data` fails per harness on altered output and passes on current data |
| OUT-004 | SOW-024 OBJ-005 | REQ-007 | AC-005 | VER-005 | Zero engine-attributed opens of synthetic scratch credential fixtures and no planted value in any engine output or file, per harness |
| OUT-001 | SOW-044 OBJ-009 | REQ-003 | AC-006 | VER-006 | Each baseline behaviour mapped to a scenario passing on every harness |
| OUT-002 | SOW-024 SOW-044 OBJ-005 OBJ-009 | REQ-008 REQ-009 CLM-001 | AC-007 | VER-007 | Safety scan pass and the diff read against CLM-001 |
