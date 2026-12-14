---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-03-02
package_id: PKG-03
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-018, SOW-019, SOW-021, SOW-025, SOW-079, SOW-080, SOW-081, SOW-082, SOW-142]
package_objective_refs: [OBJ-005]
---

# Scope of Work — DEL-03-02 Managed Installs Module

## Purpose and Objective Traceability

Getting a harness onto the machine is a job of its own, and it changes for
reasons unrelated to running one. This deliverable moves managed installs out
of the engine crate into `crates/install`, behind the core's install port,
with the shared folder every Chirality application uses left exactly as it
is, so a contained host can build the adapters without the download and
archive code, and the desktop engine still installs, updates and rolls back
each harness as before.

It serves SOW-018, SOW-019, SOW-021 and SOW-025 under OBJ-005
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §11 and §14, `PKG-03`). It
adds `MOD-08` and changes `MOD-10`.

- **OUT-001** — The crate `crates/install` (`MOD-08`): the shared folder, release channels, download, checksum and version probe, staging, promotion, roll back, pruning, leases and Codex's pending version, implementing `HarnessInstalls`.
- **OUT-002** — The desktop assembly's launch wiring: a managed launch that holds its lease and a `path_override` launch that runs unleased, both through the `IF-01` launcher seam.
- **OUT-003** — The assembly crate `crates/engine` with no install code left in it.

## Deliverable Definition — Ontology

**Terms.**

- *Managed Install, `path_override`*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *Shared folder.* The layout `docs/harnesses.md` §The shared folder defines (`IF-04`, frozen).
- *`HarnessInstalls`.* The core's port for install state and lifecycle operations (`IF-13`). It offers no launch.
- *Lease.* The shared lock on `<version>/.in-use`, held from opening the `Anchor` until the launched child has exited and been reaped.
- *Install code.* Code that reads release channels, downloads, extracts, verifies, stages, promotes, rolls back, prunes or leases a managed version.

**Boundary.**

- **CLM-001** — The `HarnessInstalls` port is defined by `DEL-02-01`, and the desktop assembly `MOD-10` is created there. `crates/anchor`, the launcher seam and the supervisor are `DEL-03-03`'s. Minimum and Tested Versions are `DEL-03-01`'s, which follows this deliverable. Restarting Codex's app-server when a pending version is applied is the Codex adapter's (`DEL-04-03`). The interface's harnesses view is `DEL-07-02`'s.
- Supplier sign-in and profiles stay with each supplier runtime; nothing here enters, reads or stores a credential.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — `crates/install` holds all install code and implements `HarnessInstalls`. It depends only on `crates/anchor` and `crates/core` among workspace crates, and from its first commit opens every staged and active executable through `Anchor`.
- **REQ-002** — Each harness keeps Install, Ready, Update, Cancel and Roll back, and Codex keeps Apply for its pending restart. Running work is undisturbed, nothing is bundled, nothing is found on `PATH`, nothing is downloaded unless asked, and a failed or cancelled update leaves the working version.
- **REQ-003** — A release is installed only when it is the supplier's unmodified official one, its download matches the digest the channel publishes, and its version probe through `Anchor` answers the channel's version.
- **REQ-004** — The shared folder's layout is unchanged: `active.json` changes only by atomic rename under `.lock`, a leased version is never pruned, promoted releases are read-only, and a Codex release matches `.verified.json` before launch. A folder written by `v0.4.0` reads and promotes unchanged, and a folder written by this crate is read by `v0.4.0`.
- **REQ-005** — The assembly composes launches through the `IF-01` launcher seam: a managed launch takes and holds its lease; a `path_override` launch is not managed, takes no lease and has no mode in the standard interface. `HarnessInstalls` itself launches nothing.
- **REQ-006** — `crates/engine` holds no install code, and `crates/adapters` does not depend on `crates/install`, so the adapters build without its download and archive dependencies.
- **REQ-007** — The install tests move with the code and pass in the new crate with their assertions unchanged.
- **REQ-008** — In the same change, the live `execution/PRODUCT_STRUCTURE.md` gives `MOD-08` its row, Locations and definer path, `IF-04`'s provider becomes `MOD-08`, and the workspace members gain `crates/install`.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: defining the install port and creating the assembly (`DEL-02-01`), the `Anchor` crate and launcher seam (`DEL-03-03`), Minimum and Tested Versions (`DEL-03-01`), the Codex app-server restart (`DEL-04-03`) and the interface's harnesses view (`DEL-07-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — The install tests pass in `crates/install`, with the same tests and assertions as before the move.
- **AC-002** — A shared folder written by `v0.4.0` is read, updated, promoted and rolled back by the new crate with its layout unchanged, and the folder it leaves is read by `v0.4.0`.
- **AC-003** — A managed launch holds its version's lease until its child has been reaped, so a prune skips that version meanwhile; a `path_override` launch takes no lease.
- **AC-004** — `cargo metadata` shows `crates/install` depending on `crates/anchor` and `crates/core` only among workspace crates, and `crates/adapters` not depending on `crates/install`.
- **AC-005** — No install code remains in `crates/engine`.
- **AC-006** — `execution/PRODUCT_STRUCTURE.md` names `MOD-08` at `crates/install` as `IF-04`'s provider, and the gate's boundary check passes.
- **AC-007** — The delivering diff performs none of the acts CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The move changes no behaviour: code and tests move together, and any edit beyond paths and visibility is named in the delivering pull request.
- Release channels in tests point at a loopback server, as today; no test downloads from a supplier.

**How each criterion is examined.**

- **VER-001** — Comparison with a named reference (the install tests and their assertions at the parent commit): a test dropped, weakened or rewritten in the move differs.
- **VER-002** — Executable check (observes a scratch shared folder written by a `v0.4.0` build through read, update, promote and roll back by the new crate, then read by `v0.4.0`): a changed file name, record shape or lock rule fails on one side.
- **VER-003** — Executable check (observes the lease and a prune attempt during a managed launch, and the absence of a lease on a `path_override` launch): an unleased managed launch is pruned under it, and a leased `path_override` launch is reported.
- **VER-004** — Executable check (reads `cargo metadata`): an extra workspace dependency, or the adapters reaching `crates/install`, is reported.
- **VER-005** — Judgment by the independent reviewer of the delivering pull request: reads `crates/engine` after the change against the Ontology's install code; anything left that reads channels, stages, promotes or leases fails.
- **VER-006** — Executable check (runs the gate's boundary check at the delivering head): a Location that does not resolve, or a dependency against the Module order, fails.
- **VER-007** — Judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001; a port change, an `Anchor` change, a version-record change, a restart change or an interface change fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *The shared folder never breaks.* Applications at different engine revisions share it, so better is zero difference in what a `v0.4.0` build and this crate read and write. This is never traded for a simpler record or lock.
- **AX-002** — *One job per crate.* Better is less in the assembly and nothing about downloads in what a contained host compiles. This is never bought by a change in install behaviour.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-018 SOW-019 OBJ-005 | REQ-002 REQ-003 REQ-007 | AC-001 | VER-001 | The same install tests and assertions pass in the new crate |
| OUT-001 | SOW-021 OBJ-005 | REQ-004 | AC-002 | VER-002 | A `v0.4.0` folder round-trips through both builds unchanged |
| OUT-002 | SOW-018 SOW-025 OBJ-005 | REQ-005 | AC-003 | VER-003 | Managed launches leased until reaped; `path_override` unleased |
| OUT-001 | SOW-018 OBJ-005 | REQ-001 REQ-006 | AC-004 | VER-004 | The crate graph `cargo metadata` reports |
| OUT-003 | SOW-018 OBJ-005 | REQ-006 | AC-005 | VER-005 | `crates/engine` read for install code |
| OUT-001 | SOW-021 OBJ-005 | REQ-008 | AC-006 | VER-006 | The boundary check passes with `MOD-08` placed |
| OUT-001 | SOW-018 OBJ-005 | REQ-009 CLM-001 | AC-007 | VER-007 | The delivering diff, read against CLM-001 |
