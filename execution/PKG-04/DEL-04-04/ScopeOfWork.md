---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-04-04
package_id: PKG-04
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-034, SOW-069, SOW-076]
package_objective_refs: [OBJ-004, OBJ-008]
---

# Scope of Work — DEL-04-04 Access Ceiling per Adapter

## Purpose and Objective Traceability

When one agent assigns work to a thread, the person's grant of access to the
assigning thread must not become a way to get more. On Codex the engine
already holds that line. Once assignment crosses harnesses, the assigner and
the assigned thread may be on different harnesses whose access settings have
different shapes, and each harness knows its own settings. This deliverable
makes every adapter enforce, for its harness, that an assigned thread starts
no higher than its assigner's access, so the line holds on every pair of
harnesses before cross-harness assignment is built on it. A higher level is
still reached the only way it should be: the harness asks the person.

It serves SOW-034 under OBJ-008 (`execution/_Decomposition/DECOMPOSITION.md`
§3 Assignment and subagents, §4, §8 phase 4, §14). It is examined against the
`MustHold` of `IF-06`.

- **OUT-001** — In each adapter (Codex, Claude Code, Antigravity), through `IF-13`'s access ceiling, a mapping between the harness's own access settings and the harness-neutral access type, and the start of an assigned thread at or below a given ceiling.
- **OUT-002** — Port-level tests for every ordered pair of harnesses and every assigner access level, including pairs whose settings are unknown or not comparable.

## Deliverable Definition — Ontology

**Terms.**

- *Access level.* What a harness lets its agent do without asking the person: Codex's sandbox and approval policy, Claude Code's permission mode, Antigravity's equivalent settings, at each harness's Tested Version.
- *Harness-neutral access type.* The `IF-03` type in which the core states an access level without naming a harness. Its definition is `DEL-02-05`'s.
- *Ceiling.* The assigner's access level, in the neutral type, given at the port when an assigned thread is opened.
- *At or below.* The assigned thread's starting level grants nothing the ceiling does not grant.
- *Unknown.* The ceiling, or the target harness's mapping of it, cannot be established, for example after a restart before the engine has seen the assigner start a turn.
- *Not comparable.* The target harness has no level matching the ceiling, because the two harnesses' settings divide access differently.
- *Demonstrated safe subset.* A target harness level proven to grant nothing outside the assigner's grants; a harness's lowest-named level is accepted only when it is demonstrably a subset of the assigner's grants, not merely by name.

**Boundary.**

- **CLM-001** — The harness-neutral access type is `DEL-02-05`'s. The `chirality` tools, cross-harness delivery and the call that opens an assigned thread with a ceiling are `DEL-02-04`'s. The routing index that records who assigned a thread is `DEL-02-02`'s. Per-tool approval of application tools is `DEL-05-02`'s. The `IF-13` port that carries the ceiling is `DEL-02-01`'s.
- **CLM-002** — The ceiling bounds where a thread starts and nothing else. Every later request for more access is the harness's own request to the person, and the engine neither answers it nor adds a permission model of its own (`PRD/REQ-012`, PRD §7).

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — Each adapter maps its harness's access settings to and from the harness-neutral access type for every level the harness offers at its Tested Version.
- **REQ-002** — When the port opens an assigned thread with a ceiling, the adapter starts it at or below that ceiling on its harness, on every harness and for every assigner harness.
- **REQ-003** — When the ceiling is unknown or not comparable on the target harness, the adapter starts the assigned thread only at a target level that is a demonstrated subset of the assigner's grants (never accepting a harness's lowest level merely by name if it could still grant something the assigner lacks); where no target level is demonstrably a subset of the assigner's grants, the adapter returns a typed refusal and starts no child thread.
- **REQ-004** — An assigned thread reaches a higher level only through its harness's own permission request, passed to the person unaltered; no adapter raises a thread's level by itself or answers that request.
- **REQ-005** — An assigned thread's starting level is never above its assigner's on any pair of harnesses (`IF-06` `MustHold`).
- **REQ-006** — The Codex ceiling keeps today's results: the recorded assignment replays, `assignment_access` among them, pass unchanged.
- **REQ-007** — This deliverable shall perform no act owned by another deliverable: the neutral access type (`DEL-02-05`), the `chirality` tools and cross-harness delivery (`DEL-02-04`), the routing index (`DEL-02-02`), per-tool approval (`DEL-05-02`) and the port definition (`DEL-02-01`) are each cited to its owner in CLM-001.

**Open.**

- **TBD-001** — Exact cross-harness grant-subset table for every pair of Tested Version levels awaits `DEL-02-05`'s concrete neutral access type; REQ-003's subset-or-refuse rule holds for whatever table is settled.

### Acceptance criteria

- **AC-001** — For each harness, every access level it offers at its Tested Version maps to the neutral type and back, and the test enumerating them is derived from the supplier's own list of levels, not from the mapping.
- **AC-002** — At the adapter port, for each of the nine ordered pairs of harnesses and every assigner level, the assigned thread starts at or below the ceiling, shown by the level the harness reports for the started thread.
- **AC-003** — For an unknown ceiling and for each not-comparable pair, the adapter either starts at a target level proven to be a subset of the assigner's grants or, in a case with no demonstrably safe target level, returns a typed refusal and starts no child thread.
- **AC-004** — On each harness, an assigned thread that needs more access raises the harness's own permission request, which reaches the person unaltered, and the action runs only once the person grants it.
- **AC-005** — The recorded assignment replays, `assignment_access` among them, pass unchanged.
- **AC-006** — The independent reviewer, examining the change against `IF-06`'s `MustHold`, finds no path by which an assigned thread starts above its assigner, and no permission model added over a harness's own.
- **AC-007** — The delivering diff makes no change owned by another deliverable in CLM-001.

## Production and Verification Method — Praxeology

**Method choices.**

- Each adapter owns its own mapping, because only it knows its harness's settings; the core compares only neutral values.
- Unknown and not-comparable resolve to the stricter outcome, so an error in the mapping can only start a thread lower than it might, never higher.
- Tests run at the port against recorded frames, with the started thread's level read from what the harness reports, not from what the adapter asked for.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference: each supplier's own list of access settings at its Tested Version; a level missing from the mapping, or mapped to a different grant, differs.
- **VER-002** — AC-002, executable check: observes the level each harness reports for the started thread across all nine pairs and every assigner level; an adapter that passes the ceiling through on one pair and not another fails on that pair.
- **VER-003** — AC-003, executable check: observes the started level for an unknown ceiling and for each not-comparable pair, checking that any started level is a demonstrated subset of the assigner's grants, and runs a case with no demonstrably safe target level observing a typed refusal with zero child thread starts; an adapter that falls back to a harness default, to the assigner's raw setting, or to a lowest-named level granting something the assigner lacks fails.
- **VER-004** — AC-004, executable check: observes, on each harness's recorded frames, the permission request reaching the person unaltered and the action running only after the person's grant; an adapter that grants or raises access itself fails.
- **VER-005** — AC-005, executable check: observes the recorded assignment replay results with their files untouched; a changed Codex ceiling fails `assignment_access`.
- **VER-006** — AC-006, judgment by the independent reviewer: reads each adapter's start path against `IF-06`'s `MustHold` and PRD §7, running the pair tests at the reviewed commit; a start path that skips the ceiling fails.
- **VER-007** — AC-007, judgment by the independent reviewer: reads the diff against CLM-001; a change to the neutral type or to the `chirality` tools fails.

## Governing Values and Decisions — Axiology

- **AX-001** — *Never above the assigner.* Better is a ceiling that holds on more pairs and levels; the target is every pair and every level. This is never bought by an engine permission model, an answered request or a refused assignment the harness could have started lower.
- **AX-002** — *Strict when unsure.* Better is an unknown or not-comparable case resolved only to a demonstrated subset of the assigner's grants, or refused with no child started when none exists. This is never bought by starting a thread at a target level that grants anything the assigner lacks, even if that level is the target harness's lowest.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-034 OBJ-008 | REQ-001 | AC-001 | VER-001 | Each harness's levels mapped against its supplier list |
| OUT-002 | SOW-034 OBJ-008 | REQ-002 REQ-005 | AC-002 | VER-002 | Started levels for all nine pairs and every assigner level |
| OUT-002 | SOW-034 OBJ-008 | REQ-003 TBD-001 | AC-003 | VER-003 | Demonstrated subset start or typed refusal with no child started for unknown, not-comparable, and unsafe-target cases |
| OUT-002 | SOW-034 OBJ-008 | REQ-004 CLM-002 | AC-004 | VER-004 | Permission request unaltered and the action run only on the person's grant |
| OUT-001 | SOW-034 OBJ-008 | REQ-006 | AC-005 | VER-005 | Assignment replays pass with files untouched |
| OUT-001 | SOW-034 OBJ-008 | REQ-005 CLM-002 | AC-006 | VER-006 | Review record against `IF-06` `MustHold` |
| OUT-001 | SOW-034 OBJ-008 | REQ-007 CLM-001 | AC-007 | VER-007 | The diff read against CLM-001 |
