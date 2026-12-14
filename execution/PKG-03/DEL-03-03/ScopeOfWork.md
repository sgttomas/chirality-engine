---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-03-03
package_id: PKG-03
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-022, SOW-026, SOW-049, SOW-084]
package_objective_refs: [OBJ-005, OBJ-010]
---

# Scope of Work — DEL-03-03 Anchor Crate, Launcher Seam and Process-Group Supervisor

## Purpose and Objective Traceability

Every harness the engine runs is a program from another project, and what the
engine launches must be exactly what it verified, and must leave nothing
running when it ends. This deliverable gives verified launch a crate of its
own, makes one supervisor the only owner of a launched supplier's process
group and its reaping, gives launches a single seam that returns only a
supervised child, and moves all three adapters onto it and onto a frame
transport seam, so that every harness's recorded frames can be replayed in
pull requests.

It serves SOW-022, SOW-026 and SOW-049 under OBJ-005 and OBJ-010
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §11, §12 and §14, `PKG-03`).
It changes `MOD-01`, which defines `IF-01` from here on, and the adapters of
`MOD-09`, which until they are carved still sit in `crates/engine`.

- **OUT-001** — The crate `crates/anchor`, carved from `crates/embedded`: `probe`, `Anchor` and the per-platform anchoring.
- **OUT-002** — The `IF-01` launcher seam: a launch returns a sealed `SupervisedChild` that only `Anchor::spawn` constructs, with a test double behind a Cargo feature that cannot be on in a release build.
- **OUT-003** — The supervisor: each supplier in its own process group, the group ended before the child is reaped, on requested Stop and on spontaneous death.
- **OUT-004** — All three adapters launching through `MOD-01`'s pipes and reading and writing supplier frames through a frame transport seam that a recording can stand in for.

## Deliverable Definition — Ontology

**Terms.**

- *`Anchor`*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines it.
- *Launcher seam.* The one way an adapter obtains a running supplier: it asks for a launch and receives a `SupervisedChild`.
- *`SupervisedChild`.* The launched supplier's pipes and a handle to ask for Stop. It exposes no way to wait on, kill or reap the process outside the supervisor, and only `Anchor::spawn` constructs one.
- *Supervisor.* The one owner of a launched child: it starts it in a new process group, ends that group before reaping the child, and reaps it.
- *Test double.* A `SupervisedChild` built without a real launch, for tests, available only under a Cargo feature.
- *Frame transport seam.* The point in `MOD-09` where an adapter reads and writes whole supplier frames, so recorded frames can replace a live process.
- *Platform seam.* Per-platform code (descriptor or inode anchoring on Unix, handle and Job Object on Windows, process groups) kept behind one interface per concern, so another platform adds an implementation without changing callers.

**Boundary.**

- **CLM-001** — The host launch wrapper and exposure of the held file's canonical path are `DEL-03-04`'s. Removing the Codex contained engine from `crates/embedded`, and `IF-02` with it, is `DEL-06-01`'s. Composing the managed (leased) and `path_override` (unleased) launches through the seam is `DEL-03-02`'s. Recording all three harnesses' frames and the conformance suite are `DEL-04-02`'s, which follows this deliverable. Moving adapters onto the core's ports is `DEL-02-01`'s and `DEL-04-03`'s.
- macOS on Apple silicon is the built and qualified platform. Windows and Linux as qualified targets are out of scope (SOW-050); their seams are kept.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `crates/anchor` holds `probe`, `Anchor`, the launcher seam and the supervisor, and nothing specific to a harness. `crates/embedded`'s contained engine depends on it and keeps passing its own tests unchanged. No re-export of the old path is kept.
- **REQ-002** — Nothing runs before its digest is checked, and the file hashed is the file run: through the held descriptor or inode on Unix, or a handle that refuses writers on Windows, never a path looked up again. Where a platform cannot establish this, the launch fails with a typed error.
- **REQ-003** — Each supplier starts in a process group of its own. On a requested Stop and when the supplier dies on its own, the supervisor ends the group while the supplier is still unreaped, then reaps it; where the operating system does not allow this, the limit is stated in `IF-01`.
- **REQ-004** — The supervisor is the only party that waits on or reaps a launched child, and `SupervisedChild` cannot be constructed outside `Anchor::spawn`.
- **REQ-005** — The test double exists only under a Cargo feature, and a release build with that feature on fails to compile.
- **REQ-006** — Codex, Claude Code and Antigravity all launch through the launcher seam and exchange frames through the frame transport seam, and recorded Claude Code and Antigravity frames replay through it.
- **REQ-007** — A turn-level Stop on Codex's shared app-server ends that turn only; the app-server and its other threads keep running.
- **REQ-008** — The platform seams stay clean: the crate's per-platform anchoring and process-group code compiles for a Linux and a Windows target named in `docs/harnesses.md` §Supported targets.
- **REQ-009** — In the same change, the live `execution/PRODUCT_STRUCTURE.md` gives `MOD-01` its Locations at `crates/anchor` and `IF-01` its definer path, `docs/embedding.md` names the new crate, and the workspace members gain `crates/anchor`.
- **REQ-010** — Which fixture source supplies the recorded Claude Code and Antigravity frames for REQ-006 before the full conformance suite lands is open (for example a minimal capture taken from each real runtime as a named reference-data change); the integrator of `PKG-03` settles the source before this deliverable starts, and at least one recorded Claude Code frame and one recorded Antigravity frame must replay through the frame transport seam before this deliverable is accepted.
- **REQ-011** — This deliverable shall perform no act owned by another deliverable: the host launch wrapper (`DEL-03-04`), removing the Codex contained engine (`DEL-06-01`), composing managed and `path_override` launches (`DEL-03-02`), the cross-harness capture and conformance suite (`DEL-04-02`), and moving adapters onto the core's ports (`DEL-02-01`, `DEL-04-03`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — The `Anchor` tests pass in `crates/anchor`, including a digest mismatch that runs nothing and a file swapped at its path after `open` that is not the file run.
- **AC-002** — The contained engine's tests in `crates/embedded/tests` pass unchanged.
- **AC-003** — A supplier stand-in that starts a grandchild leaves no grandchild running after a requested Stop and none after the stand-in exits on its own, on macOS, and the supervisor ends the process group before reaping the leader in both cases.
- **AC-004** — Only the supervisor waits on or reaps a launched child, and no public path builds a `SupervisedChild` other than `Anchor::spawn`.
- **AC-005** — A release build with the test-double feature on fails, and one with it off succeeds.
- **AC-006** — Recorded Claude Code and Antigravity frames replay through the frame transport seam, and the recorded Codex tests pass through it.
- **AC-007** — With two threads on one Codex app-server, stopping a turn on one leaves the other's turn running to completion.
- **AC-008** — `crates/anchor` type-checks for a Linux and a Windows target from the supported-targets table.
- **AC-009** — The gate's boundary check passes with `MOD-01` at `crates/anchor`, and `docs/embedding.md` names it.
- **AC-010** — The delivering diff performs none of the acts CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- `crates/anchor` is carved first with no change in behaviour; the supervisor and seam follow in the same deliverable, and the adapters move last.
- Lifecycle tests use a small test program as the supplier stand-in, since they examine the operating system's process handling rather than a supplier's wire.

**How each criterion is examined.**

- **VER-001** — Executable check (observes `Anchor` opening, digest checking and launching, with a mismatch and with a file swapped at its path after `open`): an implementation that re-resolves the path runs the swapped file.
- **VER-002** — Comparison with a named reference (`crates/embedded/tests` as they stand at the parent commit): a contained-engine test changed or failing differs.
- **VER-003** — Executable check (observes both the ordering of group termination relative to leader reap and the process table for the stand-in's grandchild on requested Stop and on spontaneous exit): an implementation that kills only the supplier, or reaps the leader before signaling and ending the process group, fails even if the grandchild later exits.
- **VER-004** — Judgment by the independent reviewer of the delivering pull request, who runs the lifecycle tests themselves: reads the public API of `crates/anchor` and every wait or kill on a child process in the workspace against `IF-01`'s `MustHold`; a second waiter or a public constructor fails.
- **VER-005** — Executable check (builds the crate in release with the test-double feature on and off): a release build that compiles with the feature on fails the check.
- **VER-006** — Executable check (replays recorded frames for all three harnesses through the frame transport seam): an adapter still reading its pipe directly cannot be fed the recording.
- **VER-007** — Executable check (observes two threads' turns on one recorded Codex app-server while one is stopped): an implementation that ends the process group on a turn Stop ends the other turn.
- **VER-008** — Executable check (`cargo check` of `crates/anchor` for one Linux and one Windows target): platform code that only compiles on macOS fails.
- **VER-009** — Executable check (runs the gate's boundary check at the delivering head) with judgment by the independent reviewer reading `docs/embedding.md`: an unresolved Location, a dependency against the order or a stale crate name fails.
- **VER-010** — Judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001; a wrapper, a contained-engine removal, launch composition, a capture beyond REQ-010's or a port change fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *What was verified is what runs, and nothing outlives it.* Better is fewer parties able to launch, wait on or kill a supplier; the target is one supervisor. This is never bought by weakening the digest claim or the typed failure where a platform cannot keep it.
- **AX-002** — *One way to launch.* Better is one seam every adapter and the installs share, in place of launch code in several places. This is never bought by losing a Windows or Linux seam.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-022 OBJ-005 | REQ-001 REQ-002 | AC-001 | VER-001 | A mismatch runs nothing and a swapped path is not what runs |
| OUT-001 | SOW-022 OBJ-005 | REQ-001 | AC-002 | VER-002 | `crates/embedded/tests` pass unchanged |
| OUT-003 | SOW-026 OBJ-005 | REQ-003 | AC-003 | VER-003 | No grandchild after Stop or after spontaneous exit |
| OUT-002 | SOW-026 OBJ-005 | REQ-004 | AC-004 | VER-004 | One waiter, one constructor, read against `IF-01` |
| OUT-002 | SOW-022 OBJ-005 | REQ-005 | AC-005 | VER-005 | Release build fails with the test double on |
| OUT-004 | SOW-022 OBJ-005 OBJ-010 | REQ-006 REQ-010 | AC-006 | VER-006 | Frames for all three harnesses replay through the seam |
| OUT-003 | SOW-026 OBJ-005 | REQ-007 | AC-007 | VER-007 | The other thread's turn completes |
| OUT-001 | SOW-049 OBJ-010 | REQ-008 | AC-008 | VER-008 | `cargo check` passes for Linux and Windows targets |
| OUT-001 | SOW-022 OBJ-010 | REQ-009 | AC-009 | VER-009 | Boundary check passes; documents name the crate |
| OUT-002 | SOW-022 OBJ-005 | REQ-011 CLM-001 | AC-010 | VER-010 | The delivering diff, read against CLM-001 |
