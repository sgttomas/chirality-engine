---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-07-02
package_id: PKG-07
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-042]
package_objective_refs: [OBJ-005]
---

# Scope of Work — DEL-07-02 Harness Lifecycle in the Interface

## Purpose and Objective Traceability

A person opening an application for the first time may have no harness
installed. From inside the application they install one, sign in through that
supplier, add a project and start; later they update and roll back without
disturbing running work, apply Codex's pending restart when nothing runs, and
find every thread where it was after quitting (`docs/PRD.md` §5 scenario 1).
This deliverable gives the interface package's `FirstUse` and `Harnesses`
parts that whole lifecycle for Codex, Claude Code and Antigravity as three
equal managed installs, offering each action by the state the engine reports
and nothing else.

It serves SOW-042 under OBJ-005 (`execution/_Decomposition/DECOMPOSITION.md`
§4, §8, §14). It lands in `MOD-05` only.

- **OUT-001** — The `FirstUse` and `Harnesses` parts of `@chirality/engine-ui`, offering Install, progress and Cancel, Update, Roll back, and Apply for Codex, by each harness's reported state, for all three harnesses through the same parts.
- **OUT-002** — Interface tests, per harness, on engine-produced data, covering install, Cancel, update, roll back and Apply, threads kept through an update, and threads where they were after a restart.

## Deliverable Definition — Ontology

**Terms.**

- *Harness state.* What the engine's snapshot and `Harness` events report for one harness: whether it is managed, its usable installation, an operation in flight or its last failure, its runtime, and, for Codex, the running version and whether a restart is pending (`docs/harnesses.md` §What the snapshot shows).
- *Lifecycle action.* Install, Cancel, Update, Roll back, and Apply for Codex. Each is an engine operation the interface calls; progress and results arrive as events.
- *Minimum Version, Tested Version.* As `DECOMPOSITION.md` §2 defines them. The engine reports them; `DEL-03-01` adds them to the API. Whether the parts show a harness's Tested Version to the person is TBD.
- *Equal managed installs.* All three harnesses shown through the same parts and actions, differing only where their reported state differs. None is shown as a special pinned install.
- *Engine-produced data.* Replay data in `packages/ui/src/testing/engine-data` written by the engine's export from engine runs, never written by hand.

**Boundary.**

- **CLM-001** — The engine's install, update, cancel, rollback and promotion behaviour, the shared folder and the leases belong to `DEL-03-02`. Minimum and Tested Versions and their API fields belong to `DEL-03-01`. The harness-neutral operations and state the parts call and read belong to `DEL-02-05`. The `engine:<method>` commands that carry those operations belong to `DEL-07-01`. Capability-gated conversation actions, diffs, subagents and assignments belong to `DEL-07-03`. The per-harness engine data comparison (`interface_data`) belongs to `DEL-04-02`. Sign-in flows belong to each supplier runtime; the engine never enters or reads a credential. The live walk of `docs/PRD.md` §5 scenario 1 on each harness at release belongs to the owner. An application's own layout around the parts belongs to that application.
- This deliverable changes no engine behaviour: it shows what the engine reports and calls what the engine offers.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `FirstUse` and `Harnesses` show Codex, Claude Code and Antigravity through the same parts and actions, each offered only by that harness's reported state. No harness is presented as a special pinned install.
- **REQ-002** — A managed harness that is not installed offers Install. An install or update in flight shows its progress and Cancel. After Cancel the harness shows its working version unchanged, or Install again if it had none.
- **REQ-003** — An installed harness shows its version, with Update when an update is available and Roll back when a rollback version exists. A failed install, update or rollback shows its message beside the working version, which stays usable.
- **REQ-004** — A managed harness below its Minimum Version offers Update when an update is available and Install, which repairs it, otherwise, on first use too.
- **REQ-005** — For Codex, the parts show the running version and offer Apply while a restart is pending. Apply is never offered for Claude Code or Antigravity, and a person who has no Codex is never asked to apply anything.
- **REQ-006** — An update, rollback or Apply of a harness leaves every running turn of every thread shown as it was; the parts close, reset or hide no thread because its harness changed version.
- **REQ-007** — The person can sign in through the supplier of an installed harness that needs it, and add a project, from first use. The interface takes no credential.
- **REQ-008** — After the application quits and starts again, every thread is shown under its project and harness where it was.
- **REQ-009** — The interface tests that examine REQ-002 to REQ-008 replay engine-produced data for each of the three harnesses. Where the engine-produced data for install, Cancel, update, rollback and Apply comes from is open (TBD-001): the producer must be named before this deliverable starts, and if producing it needs engine code beyond the existing export, that change lies outside `MOD-05` and goes to the integrator before this deliverable lands.
- **REQ-010** — This deliverable shall perform no act owned by another deliverable: engine install behaviour (`DEL-03-02`), version fields (`DEL-03-01`), the harness-neutral API (`DEL-02-05`), the IPC commands (`DEL-07-01`), capability-gated conversation parts (`DEL-07-03`) and the engine data comparison (`DEL-04-02`) are each cited to its owner in CLM-001.

**Open.**

- **TBD-001** — Provenance of engine-produced lifecycle replay data (install, Cancel, update, rollback, Apply) for all three harnesses: the producing deliverable or export extension must be named by the integrator before this deliverable starts.

### Acceptance criteria

- **AC-001** — For each of the three harnesses, an interface test on engine-produced data shows Install offered when the harness is managed and not installed, progress and Cancel during the install, and, after Cancel, the state the harness had before.
- **AC-002** — For each of the three harnesses, an interface test on engine-produced data shows Update offered when an update is available, progress and Cancel during it, Roll back offered when a rollback version exists, the earlier version shown after rollback, and a failed or cancelled update leaving the working version shown with any failure message beside it.
- **AC-003** — For each of the three harnesses, a test on engine-produced data for a harness below its Minimum Version shows Update when one is available and Install otherwise, in `FirstUse` and in `Harnesses`.
- **AC-004** — On Codex engine data with a restart pending, the running version and Apply are shown, and after Apply the running version equals the active version and Apply is gone. On Claude Code and Antigravity data, Apply is never offered.
- **AC-005** — On engine-produced data where a turn is running while its harness updates or rolls back, the thread and its running turn stay shown unchanged until the turn's own events change them.
- **AC-006** — On engine-produced data from a fresh engine after a restart, every thread of each harness is listed under its project as it was before.
- **AC-007** — The data every test above replays equals what the engine's export produces from the engine's own runs.
- **AC-008** — At release, the owner walks `docs/PRD.md` §5 scenario 1 on each harness with their own sign-in, from no harness installed to update, roll back, Apply and restart, and finds it holds.
- **AC-009** — The delivering diff changes no Module other than `MOD-05` (tests and scripts under `packages/ui` sit outside the product partition) and performs none of the acts REQ-010 excludes.

## Production and Verification Method — Praxeology

**Method choices.**

- The parts decide what to offer only from the harness state the engine reports. They hold no per-harness rule that the state does not carry.
- Tests are written once and run for each harness, so an action that differs between harnesses differs because the reported state differs.
- Replay data comes from the engine's export and is regenerated, never merged by hand.
- No test asserts wording; tests find actions by their role and observe what is offered or withheld.

**How each criterion is examined.**

- **VER-001** — AC-001 and AC-002, executable check: observes, per harness on replayed engine data, which lifecycle actions the parts offer and what they show before, during and after install, Cancel, update, rollback and a failed update; parts that offer an action the state does not allow, lose the working version or treat one harness differently fail it.
- **VER-002** — AC-003, executable check: observes the actions `FirstUse` and `Harnesses` offer for each harness's below-minimum state; parts that offer neither Update nor Install, or that differ between harnesses, fail it.
- **VER-003** — AC-004, executable check: observes Apply and the running version on Codex data with a restart pending and after Apply, and the absence of Apply on the other two harnesses; parts that offer Apply outside a pending Codex restart fail it.
- **VER-004** — AC-005, executable check: observes the store and view of a thread with a running turn across replayed update and rollback events; parts that drop, reset or hide the thread fail it.
- **VER-005** — AC-006, executable check: observes the thread list built from a fresh engine's snapshot after restart against the list before it; a missing or misplaced thread fails it.
- **VER-006** — AC-007, comparison with a named reference: the engine's export (`crates/engine/src/testkit/export.rs`) run by the `interface_data` comparison; replay data that differs from it fails.
- **VER-007** — AC-008, judgment by the owner at release: walks scenario 1 on each harness with their own sign-in and judges whether it holds.
- **VER-008** — AC-009, judgment by the independent reviewer of the delivering pull request: reads the diff to confirm it changes no Module other than `MOD-05` (with tests and scripts permitted under `packages/ui`'s outside roots) and reads it against CLM-001 for any act REQ-010 excludes.

## Governing Values and Decisions — Axiology

- **AX-001** — *Equal harnesses.* Better is fewer places where the parts treat one harness differently from another; the target is none beyond what its reported state carries. This is never bought by hiding Codex's Apply or any action a harness's state offers.
- **AX-002** — *Only what the person needs.* Better is fewer things shown: a harness's version, its actions, progress, and a failure's message. This is never bought by withholding an action the person needs or a failure they must see.
- **AX-003** — *Subtraction.* Better is less interface code holding lifecycle rules of its own; where the engine's state already says what may be offered, the parts read it rather than repeat it. This is never bought by an action the engine would refuse being offered.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-042 OBJ-005 | REQ-001 REQ-002 REQ-003 | AC-001 AC-002 | VER-001 | Per-harness tests on engine data for install, Cancel, update, rollback and a failed update pass |
| OUT-001 | SOW-042 OBJ-005 | REQ-001 REQ-004 | AC-003 | VER-002 | Below-minimum state offers Update or Install on each harness |
| OUT-001 | SOW-042 OBJ-005 | REQ-005 | AC-004 | VER-003 | Apply shown and completed on Codex data; absent on the others |
| OUT-001 | SOW-042 OBJ-005 | REQ-006 | AC-005 | VER-004 | A running turn stays shown through an update and a rollback |
| OUT-001 | SOW-042 OBJ-005 | REQ-008 | AC-006 | VER-005 | Threads after restart match threads before it, per harness |
| OUT-002 | SOW-042 OBJ-005 | REQ-009 TBD-001 | AC-007 | VER-006 | The `interface_data` comparison passes for the data these tests replay |
| OUT-001 | SOW-042 OBJ-005 | REQ-002 REQ-003 REQ-005 REQ-007 REQ-008 | AC-008 | VER-007 | The owner's record of the live walk on each harness at release |
| OUT-001 | SOW-042 OBJ-005 | REQ-010 CLM-001 | AC-009 | VER-008 | The delivering diff, read against CLM-001 |
