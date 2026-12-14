---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-02
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-011, SOW-013, SOW-035, SOW-069, SOW-074, SOW-141, SOW-143]
package_objective_refs: [OBJ-004, OBJ-005, OBJ-008]
---

# Scope of Work — DEL-02-02 Unified Routing Index

## Purpose and Objective Traceability

In `v0.4.0` the engine finds a thread in two ways: native threads from
`harness-threads.json`, and Codex threads from Codex's own `thread/list`. A
person's threads should be found the same way whichever harness runs them,
and after a restart each should open on the harness and with the settings it
was made with. This deliverable gives the core one small local index of every
thread it routes, holding only what is needed to find and open a thread and
never what was said in it.

It serves SOW-011, SOW-013 and SOW-035 under OBJ-004 and OBJ-008
(`execution/_Decomposition/DECOMPOSITION.md`, §8, §13 and §14). The assignment
fields of SOW-035 are added by DEL-02-04.

- **OUT-001** — One routing index in `MOD-02` recording, for every thread the engine routes, its harness, project, native session ID, settings, title and recency.
- **OUT-002** — The removal of the `harness-threads.json` index from `MOD-09` and of the Codex-only `thread/list` routing.
- **OUT-003** — Restart and rediscovery tests on all three harnesses.

## Deliverable Definition — Ontology

**Terms.**

- *Routing Index*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines it.
- *Settings.* The models and supplier settings chosen for a thread when it was created, or last changed by the person for that thread.
- *Engine-created thread.* A thread started through the engine's API, a fork the engine made, or a native subagent descendant of either that Codex reports to the engine.
- *Externally created Codex root thread.* A Codex thread with no parent that another client of the same Codex profile created. It is not the engine's to route.
- *Pre-`v0.5.0` entry.* A thread record held only in `harness-threads.json` or known only from Codex's `thread/list` before this deliverable.
- *Message text.* Any text a person, agent, tool or supplier wrote in a conversation. A thread's title is not message text.

**Boundary.**

- **CLM-001** — Adding `assigned_by` and `closed` to the index, and using them, are `DEL-02-04`'s. Moving the Codex adapter onto the ports and splitting the Codex `Store` from the core are `DEL-04-03`'s. Showing each thread where it was in the interface after quitting is `DEL-07-02`'s.
- The index's layout is private to `MOD-02`, read and written only through it. It is not a published Interface and is not part of the shared folder (`IF-04`).

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — For every engine-created thread on every harness, the index records its harness, project, native session ID, settings, title and recency, and nothing else.
- **REQ-002** — The index holds no message text and no conversation history; history is still loaded from the supplier when a thread opens.
- **REQ-003** — Listing and opening threads read the index on every harness. The engine keeps no second thread index and does not route by Codex's `thread/list`.
- **REQ-004** — After a restart, every thread in the index opens on its recorded harness with its recorded settings, whatever the default harness or settings have become.
- **REQ-005** — A harness whose executable is absent, which needs a sign-in, or which fails to start does not stop the other harnesses' threads from listing and opening, and its own threads stay in the index.
- **REQ-006** — Pre-`v0.5.0` entries are not carried over, and externally created Codex root threads are not added. Engine-created forks and Codex native subagent descendants of engine-created threads are added and found.
- **REQ-007** — A write to the index that is interrupted loses no thread recorded before it.
- **REQ-008** — The `harness-threads.json` code is removed with no reader kept for its old entries.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: the assignment fields and their use (`DEL-02-04`), the Codex adapter's move and the `Store` split (`DEL-04-03`), and the interface's view of threads after quitting (`DEL-07-02`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — Threads started on each of the three harnesses with settings other than the default open, after the default is changed and the engine restarts, on their own harness with their own settings.
- **AC-002** — After conversations carrying a distinctive sentinel text on each harness, the index's bytes contain no part of that text.
- **AC-003** — With a `harness-threads.json` from `v0.4.0` present and a Codex root thread that another client created on the same profile, neither appears in the engine's thread list; a fork the engine made and a Codex subagent descendant of an engine thread both appear.
- **AC-004** — With one harness's executable removed, the other harnesses' threads list and open, and the removed harness's threads remain in the index.
- **AC-005** — A write interrupted after it began leaves every thread recorded before it in the index when the engine next starts.
- **AC-006** — No tracked product file outside `MOD-02` reads or writes the index, and no product code names `harness-threads.json`.
- **AC-007** — The delivering change performs none of the acts CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- One index replaces two routing paths, and it holds the least a thread needs to be found and opened, so that it is never a second store of conversations (PRD §7).
- The index's file name and place in the application's data directory are this deliverable's design choice, kept private to `MOD-02`.
- Restart tests replay recorded frames in pull requests; the same scenarios run on the real runtimes locally and at release.
- Each reviewer of the delivering pull request runs AC-001 and AC-003 at the reviewed commit, because the change is to persistence and turn-session lifecycle.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (starts threads with non-default settings on each harness, changes the default, restarts the engine and opens each): fails when a thread opens on the wrong harness, with the default's settings, or not at all.
- **VER-002** — AC-002, executable check (searches the index's bytes for the sentinel after recorded conversations on each harness): fails when any message text is written to the index.
- **VER-003** — AC-003, executable check (lists threads with a `v0.4.0` `harness-threads.json` present and recorded Codex frames listing an externally created root thread, an engine fork and a subagent descendant): fails when an old entry or a foreign root thread is listed, or an engine fork or subagent descendant is missing.
- **VER-004** — AC-004, executable check (removes one harness's executable and lists and opens threads): fails when one harness's absence hides or breaks another's threads, or drops its own.
- **VER-005** — AC-005, executable check (interrupts an index write at each step and restarts the engine): fails when a previously recorded thread is missing or the index cannot be read.
- **VER-006** — AC-006, executable check (searches tracked product files for the index's file name and for `harness-threads.json`, and compiles a use of the index from `crates/adapters` as a compile-fail test): fails when another Module can reach the index or the old index survives.
- **VER-007** — AC-007, judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001; fails when the diff adds assignment fields, moves the Codex adapter or changes the interface.

## Governing Values and Decisions — Axiology

- **AX-001** — *The least metadata.* Better is fewer fields in the index. This is never bought by losing what a thread needs to open on its harness with its settings after a restart.
- **AX-002** — *One way to find a thread.* Better is one routing path for every harness, with the old index and its code deleted rather than kept beside the new one. This is never bought by losing a thread the engine created.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-003 | SOW-011 OBJ-004 | REQ-001 REQ-003 REQ-004 | AC-001 | VER-001 | Each thread opens on its harness with its settings after a restart and a changed default |
| OUT-001 | SOW-013 SOW-035 OBJ-004 OBJ-008 | REQ-002 | AC-002 | VER-002 | No sentinel text in the index's bytes |
| OUT-001 | SOW-011 SOW-035 OBJ-004 OBJ-008 | REQ-006 | AC-003 | VER-003 | Old entries and foreign root threads absent; engine forks and subagent descendants present |
| OUT-001 | SOW-011 OBJ-004 | REQ-005 | AC-004 | VER-004 | Other harnesses' threads list and open with one harness absent |
| OUT-001 | SOW-011 OBJ-004 | REQ-007 | AC-005 | VER-005 | Every earlier thread present after an interrupted write |
| OUT-002 | SOW-011 OBJ-004 | REQ-003 REQ-008 | AC-006 | VER-006 | The index is reachable only in `MOD-02`; `harness-threads.json` is gone |
| OUT-001 | SOW-011 OBJ-004 | REQ-009 CLM-001 | AC-007 | VER-007 | The delivering diff, read against CLM-001 |
