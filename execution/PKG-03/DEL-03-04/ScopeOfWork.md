---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-03-04
package_id: PKG-03
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-023, SOW-049]
package_objective_refs: [OBJ-007, OBJ-010]
---

# Scope of Work — DEL-03-04 Host Launch Wrapper

## Purpose and Objective Traceability

A contained host keeps a harness inside its own operating-system sandbox, and
must not lose digest-verified launch by doing so. This deliverable lets a host
put a launch wrapper such as `sandbox-exec` in front of an `Anchor` launch,
runs the held file through it, and tells the host, before the launch, the one
path its deny-by-default profile must allow, so the sandbox and the digest
claim hold together.

It serves SOW-023 and SOW-049 under OBJ-007 and OBJ-010
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §12 and §14, `PKG-03`). It
changes `IF-01` in `MOD-01`, and comes before contained mode on the shared
stack.

- **OUT-001** — An optional host launch wrapper on `IF-01` launches, applied after the digest check, that runs the held file and not a path looked up again.
- **OUT-002** — The held file's canonical path, exposed before spawn.
- **OUT-003** — `IF-01`'s statement that the wrapper binary is trusted by the host, outside the digest claim.

## Deliverable Definition — Ontology

**Terms.**

- *Host Launch Wrapper, Contained Host*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *Wrapper.* A program and its arguments that the host names, run in place of the supplier with the held file's name and the supplier's arguments after them, and an optional cleared environment.
- *Held file.* The file `Anchor::open` opened and hashed.
- *Held-file name.* The name the wrapper is given for the held file: on macOS, `/.vol/<dev>/<ino>`, which names the inode itself.
- *Canonical path.* The path the operating system resolves the held inode to, which a sandbox profile matches when the held-file name is executed.
- *Decoy.* A different file placed at the original pathname after `Anchor::open`.

**Boundary.**

- **CLM-001** — The launcher seam, the supervisor and process groups are `DEL-03-03`'s; this deliverable adds the wrapper to them. Using the wrapper in contained sessions is `DEL-06-01`'s for Codex and `DEL-06-02`'s for Claude Code and Antigravity.
- The sandbox profile, the choice and trust of the wrapper binary, session admission, the provider relay and any frame prescan belong to the contained host; whether the engine takes part in any of the last three stays open under the contained host's own choices (SOW-063, SOW-064, SOW-065).

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — A launch may name a wrapper. Without one, launch is unchanged.
- **REQ-002** — The wrapper is started only after the digest check, and is given the held-file name, never the original pathname, so the file hashed is the file run inside the wrapper.
- **REQ-003** — Before spawn, the host can read the held file's canonical path, so a deny-by-default profile can allow exactly it.
- **REQ-004** — Where a platform has no held-file name for a wrapper to run, a wrapped launch fails with a typed error and runs nothing. On macOS the held-file name is `/.vol/<dev>/<ino>`; every other target takes the typed error until its own held-file name is built.
- **REQ-005** — A wrapped launch is supervised as any other: the wrapper and what it runs are in the supplier's process group, and the supervisor ends that group before reaping.
- **REQ-006** — A wrapped launch with a cleared environment gives the child only the variables the launch names.
- **REQ-007** — `IF-01`'s definition states that the wrapper binary is trusted by the host and lies outside the digest claim.
- **REQ-008** — This deliverable shall perform no act owned by another deliverable: the launcher seam and supervisor (`DEL-03-03`) and contained mode on each harness (`DEL-06-01`, `DEL-06-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — On macOS, a held test executable runs through `sandbox-exec` under a deny-by-default profile that allows only its exposed canonical path: its output shows the held file ran, and a harmless operation the profile forbids succeeds in an unwrapped control run and is denied in the wrapped run.
- **AC-002** — With the held file moved and a decoy placed at the original pathname, the wrapped launch still runs the held file, and executing the decoy under the same profile is denied.
- **AC-003** — The wrapped-launch branch for targets without a held-file name returns the typed error before any process is started, and compiles for a Linux and a Windows target.
- **AC-004** — A wrapped stand-in that starts a grandchild leaves none running after a requested Stop and after it exits on its own.
- **AC-005** — A wrapped launch with a cleared environment shows the child only the named variables.
- **AC-006** — `IF-01`'s definition carries the wrapper's trust statement, and the delivering diff performs none of the acts CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The wrapper is one optional field of the existing launch specification, not a second launch path.
- The macOS test builds its own small executable and profile in a scratch folder; it uses no supplier binary.

**How each criterion is examined.**

- **VER-001** — Executable check (launches the held test executable unwrapped as a control and wrapped through `sandbox-exec` with a deny-by-default profile allowing only the exposed canonical path, having the executable attempt a harmless operation forbidden by the profile, on macOS): an implementation that exposes the wrong path fails to exec, and one that skips or ignores the wrapper allows the forbidden operation instead of denying it.
- **VER-002** — Executable check (observes which executable runs after the held file is moved and a decoy placed at the original pathname, and the profile's denial of the decoy): an implementation that passes the original pathname to the wrapper runs, or is denied, the decoy.
- **VER-003** — Executable check (`cargo check` of the crate for a Linux and a Windows target) with judgment by the independent reviewer reading the non-macOS branch, since only macOS runs tests: a branch that falls back to the original pathname, or starts a process before failing, fails.
- **VER-004** — Executable check (observes the process table for the stand-in's grandchild after Stop and after spontaneous exit, under a wrapper): an implementation that puts the wrapper outside the supervised group leaves the grandchild running.
- **VER-005** — Executable check (observes the child's environment under a wrapped, cleared launch): an inherited variable fails.
- **VER-006** — Judgment by the independent reviewer of the delivering pull request, who runs VER-001 and VER-002 themselves: reads `IF-01`'s definition for the trust statement and the diff against CLM-001; a missing statement or an act assigned elsewhere fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Sandbox and digest together.* Better is a host able to sandbox a launch without weakening what `Anchor` proves. This is never bought by running a path looked up again or a file other than the one hashed.
- **AX-002** — *A small addition.* Better is one optional field and one exposed path, not a launch mode of its own. This is never bought by dropping the typed failure on a platform that cannot name the held file.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-023 OBJ-007 | REQ-001 REQ-002 REQ-003 | AC-001 | VER-001 | The held executable runs inside the deny-by-default profile and a profile-forbidden operation is denied while succeeding unwrapped |
| OUT-002 | SOW-023 OBJ-007 | REQ-002 REQ-003 | AC-002 | VER-002 | The held file runs; the decoy is denied |
| OUT-001 | SOW-049 OBJ-010 | REQ-004 | AC-003 | VER-003 | Typed error and no process where no held-file name exists |
| OUT-001 | SOW-023 OBJ-007 | REQ-005 | AC-004 | VER-004 | No grandchild after Stop or exit under a wrapper |
| OUT-001 | SOW-023 OBJ-007 | REQ-006 | AC-005 | VER-005 | Only the named variables reach the child |
| OUT-003 | SOW-023 OBJ-007 | REQ-007 REQ-008 CLM-001 | AC-006 | VER-006 | The trust statement in `IF-01`, and the diff read against CLM-001 |
