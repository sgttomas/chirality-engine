---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-02-04
package_id: PKG-02
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-027, SOW-033, SOW-035, SOW-036, SOW-067, SOW-076, SOW-077]
package_objective_refs: [OBJ-006, OBJ-008]
---

# Scope of Work — DEL-02-04 Cross-Harness Assignment in the Core

## Purpose and Objective Traceability

In `v0.4.0` one thread can give work to another only on Codex, through a
module that reaches into Codex internals and tools given as Codex dynamic
tools. This deliverable makes assignment the core's: a thread on any harness
assigns work to a thread on any harness, messages it, reads where it stands,
receives its report and closes the assignment, with the `chirality` tools
served over the same tool plane as an application's. The engine keeps only
the routing it needs and never what was said, and an assigned thread never
starts with more access than the thread that assigned it. The Codex-only
module, its extension point and the last standard-session dynamic tools are
removed with it.

It serves SOW-027, SOW-033, SOW-035, SOW-036 and SOW-067 under OBJ-006 and
OBJ-008 (`execution/_Decomposition/DECOMPOSITION.md`, §8, §11, §13 and §14).

- **OUT-001** — Assignment in `MOD-02`: `assign`, `message`, `threads`, `read` and `close` (`IF-06`) on every harness, delivered through the shared turn-delivery queue, with one in-message sender and report mark on every harness.
- **OUT-002** — `assigned_by` and `closed` in the routing index.
- **OUT-003** — The `chirality` namespace served to every harness over the tool plane, with per-tool approval, in place of Codex `dynamicTools`.
- **OUT-004** — Recorded cross-harness assignment transcripts replacing the Codex-only assignment replays, the regenerated interface replay data, and `docs/assignment.md` rewritten for `IF-06` on every harness.
- **OUT-005** — The removal of `MOD-03`, `IF-05`, the temporary `pub` store module in `crates/core`, `assignment/delivery.rs`, the `MOD-10` to `MOD-03` edge and `chirality` `dynamicTools`, with the live `execution/PRODUCT_STRUCTURE.md` corrected.

## Deliverable Definition — Ontology

**Terms.**

- *Thread Assignment, Routing Index, Native Subagent, Queued Send*: as the Vocabulary Map of `execution/_Decomposition/DECOMPOSITION.md` §2 defines them.
- *Assigner, assigned thread.* The thread whose `assign` call started another, and the thread it started.
- *Mark.* The first part of a brief, message or report, naming the sending thread and, on a report, how the reported turn ended. The engine reads it back from the supplier's history to show who sent a message.
- *Report.* An ended turn's reply delivered back to the thread whose message started that turn. A report's own turn reports nothing.
- *Harness pair.* An ordered pair (assigner's harness, assigned thread's harness) of the three harnesses, a harness with itself included: nine pairs.
- *Identified subagent caller.* A Native Subagent whose own thread the harness names on the call, as Codex does with `_meta.threadId`.

**Boundary.**

- **CLM-001** — Mapping and enforcing the access ceiling at each adapter's port is `DEL-04-04`'s. The harness-neutral access type is `DEL-02-05`'s. Resolving a call's caller at the bridge, including attributing an unidentified subagent's call to its parent thread, and serving `0..N` namespaces are `DEL-05-01`'s. The per-tool approval field and each adapter's expression of it are `DEL-05-02`'s. The turn-delivery queue itself is `DEL-02-03`'s, and the routing index's base fields are `DEL-02-02`'s. Subagent visibility on Claude Code and Antigravity is `DEL-04-05`'s. Contained sessions, which carry no `chirality` namespace, and the removal of the last `dynamicTools` in `crates/embedded` are `DEL-06-01`'s. Replacing the gate's remaining JavaScript parsers is `DEL-01-04`'s; the core-layering check itself is retired here, on the owner's decision on TBD-002.
- The engine keeps no transcript, report or message of its own: the conversation stays in each supplier's history (PRD §7).

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — One thread can assign work to another, message it, list and read threads, and close an assignment it made, for every harness pair, with the behaviour `docs/assignment.md` states for `IF-06`.
- **REQ-002** — Briefs, messages and reports are delivered through the shared turn-delivery queue, in order and with their sender. A report's own turn reports nothing, and a closed assignment sends no more reports.
- **REQ-003** — The engine keeps, beyond the routing index of DEL-02-02, only `assigned_by` and `closed` per thread, plus the mark in each message. It keeps no transcript.
- **REQ-004** — An assigned thread never starts above its assigner's access level on any harness, and reaches a higher level only through the harness's own permission request to the person.
- **REQ-005** — A nested `assign` from an identified subagent caller is refused. A `chirality` call from a subagent the harness does not identify is taken as its parent thread's.
- **REQ-006** — The `chirality` namespace is served to every harness over the stateless MCP tool plane, and no `chirality` tool is given as Codex `dynamicTools`. An application cannot register the reserved namespace.
- **REQ-007** — Each `chirality` tool carries a per-tool approval setting. A tool marked pre-approved runs with no prompt on a harness that declares per-tool pre-approval; on one that does not, the harness's own prompt reaches the person, and the engine never answers it.
- **REQ-008** — `MOD-03`, `IF-05`, the temporary `pub` store module, `assignment/delivery.rs`, the `MOD-10` to `MOD-03` edge and every standard-session use of `dynamicTools` are removed, and the live `execution/PRODUCT_STRUCTURE.md` names `MOD-02` as `IF-06`'s provider and records none of them.
- **REQ-009** — The change rewrites `docs/assignment.md` for `IF-06` on every harness, updates the Standing of PRD/REQ-015 in `docs/PRD.md`, and regenerates the interface's assignment replay data by the engine's export, never by hand.
- **REQ-010** — This deliverable shall perform no act owned by another deliverable: the per-adapter access ceiling (`DEL-04-04`), the access type (`DEL-02-05`), caller resolution and namespaces at the bridge (`DEL-05-01`), the per-tool approval field and its expression per adapter (`DEL-05-02`), the queue itself (`DEL-02-03`), the routing index's base fields (`DEL-02-02`), subagent visibility on Claude Code and Antigravity (`DEL-04-05`), contained sessions and `crates/embedded` (`DEL-06-01`), and replacing the gate's remaining JavaScript parsers (`DEL-01-04`) are each cited to its owner in CLM-001.

### Open items

- **TBD-001** — Closed. The owner decided that all five `chirality` tools are pre-approved. A test-only setting makes one of them ask, so the prompted path is recorded on every harness beside the pre-approved one, and REQ-007 holds for both.
- **TBD-002** — Closed. The owner decided that this deliverable retires the core-layering check: its rule in `.github/scripts/safety-scan.mjs` and its cases in `.github/scripts/gate-precut-cases.mjs` and `.github/scripts/gate-scripts.test.mjs` go, with the safety scan's warrant in `.github/workflows/checks.yml` and `AGENTS.md`'s account of the scan corrected. The scan's other rules, the boundary check and `gate-del0102.test.mjs` stay.

### Acceptance criteria

- **AC-001** — For each of eight harness pairs (Codex and Claude Code to each harness, Antigravity to Codex and Claude Code), a recorded transcript shows `assign`, `message`, `threads` discovery (finding the assigned thread before reading it), `read`, a report and `close`, and replays in pull requests. Claude Code to Antigravity requires an explicit Full access choice confirmed on the assigning turn. The ordinary Claude Code launch and an Antigravity caller must each replay a refused assignment to Antigravity with no thread started under `DEL-04-04`'s access ceiling. The owner's nine-pair target remains open until Antigravity to Antigravity can meet that ceiling.
- **AC-002** — Every case the Codex-only assignment tests covered at the base commit has a counterpart among the cross-harness recordings, and each counterpart passes.
- **AC-003** — End to end on each harness, an assigned thread starts at or below its assigner's access, and a higher level appears only after the harness's own permission request is answered by the person.
- **AC-004** — A nested `assign` from a Codex subagent is refused; a `chirality` call from an unidentified subagent on Claude Code or Antigravity is taken as its parent thread's.
- **AC-005** — A pre-approved `chirality` tool runs with no prompt on each harness that declares per-tool pre-approval; on a harness that does not, the prompt reaches the person and the engine sends no answer of its own.
- **AC-006** — After a restart, a report from an open assignment reaches its assigner and a closed assignment sends none; the routing index holds no message text.
- **AC-007** — An application's attempt to register the `chirality` namespace is refused.
- **AC-008** — No tracked product file contains `MOD-03`'s code, `EngineHooks`, the temporary store module, `assignment/delivery.rs` or a standard-session use of `dynamicTools`, and the boundary check passes on the corrected `execution/PRODUCT_STRUCTURE.md`.
- **AC-009** — The `interface_data` comparison passes on the regenerated assignment replay data.
- **AC-010** — The delivering change performs none of the acts CLM-001 assigns elsewhere, keeps the `MustHold` of `IF-06`, and rewrites `docs/assignment.md` and the Standing of PRD/REQ-015 to match what it delivers.

## Production and Verification Method — Praxeology

**Method choices.**

- Assignment is one more namespace on the tool plane, so it reaches every harness the way an application's tools do and needs no harness-specific hook.
- The relation between threads is read from the routing index and from the marks in each supplier's history; nothing else is stored.
- Cross-harness transcripts are recorded on the real runtimes locally and replayed in pull requests. Each reviewer of the delivering pull request runs AC-001, AC-003 and AC-004 at the reviewed commit, because the change touches access levels, tool and subagent permission boundaries and turn-session lifecycle.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (replays the recorded transcript of each of the eight pairs and observes each call's result — obtaining the expected assigned thread via `threads` before calling `read` — and the delivered report; checks the assigning Claude Code turn's supplier-confirmed mode and the return to default on subsequent turns, then replays both refusal cases and observes the call's result and the threads that exist): fails when any of the eight pairs cannot assign, message, discover via `threads`, read, report or close, or when a refusal case's `assign` succeeds, starts a thread or fails other than with the access-ceiling refusal.
- **VER-002** — AC-002, comparison with a named reference (the list of recorded assignment tests in `crates/engine` at the base commit, each matched to a cross-harness counterpart): fails when a case covered before has no counterpart or its counterpart fails.
- **VER-003** — AC-003, executable check (assigns from each harness at each access level on recorded frames and observes the assigned thread's starting access and any permission request): fails when an assigned thread starts above its assigner or rises without the harness's own request.
- **VER-004** — AC-004, executable check (a recorded Codex subagent's `assign` and an unidentified subagent's `chirality` call on Claude Code and Antigravity): fails when a nested `assign` is admitted or a call is attributed to a thread other than the parent.
- **VER-005** — AC-005, executable check (calls a pre-approved and a non-pre-approved `chirality` tool on each harness's recorded frames and observes prompts and the engine's outgoing answers): fails when a pre-approved tool prompts where the harness can pre-approve, or the engine answers a prompt.
- **VER-006** — AC-006, executable check (restarts the engine with an open and a closed assignment, ends a turn in each assigned thread, and searches the index's bytes for message text): fails when a report is lost or sent after close, or the index holds message text.
- **VER-007** — AC-007, executable check (registers an application namespace named `chirality`): fails when the reserved name is accepted.
- **VER-008** — AC-008, executable check (searches tracked product files and `cargo metadata` for the removed items, and runs the boundary check of `DEL-01-01`): fails when any removed item survives or the structure file disagrees with the tree.
- **VER-009** — AC-009, comparison with a named reference (the committed replay data in `packages/ui/src/testing/engine-data` against what the current adapters export from the recorded frames): fails when the replay data was edited by hand or not regenerated.
- **VER-010** — AC-010, judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001, examines the change against the `MustHold` of `IF-06` in `execution/_Decomposition/DECOMPOSITION.md` §12, and reads `docs/assignment.md` against the recorded behaviour; fails when the diff does another deliverable's act, breaks the `MustHold`, or the document states behaviour the recordings do not show.

## Governing Values and Decisions — Axiology

- **AX-001** — *No harness left out.* Better is assignment that behaves the same for every harness pair, differing only where a capability flag says a supplier lacks something. This is never bought by storing conversations the suppliers already keep.
- **AX-002** — *Subtraction.* Better is less code after this deliverable than before it: one assignment path in the core, with the Codex-only module, its hook, its delivery and its dynamic tools deleted rather than kept beside it. This is never bought by losing a case the Codex-only tests covered or by loosening the access ceiling.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-033 OBJ-008 | REQ-001 REQ-002 | AC-001 | VER-001 | Eight pairs assign, message, discover via `threads`, read, report and close. Ordinary Claude Code and Antigravity callers cannot start an Antigravity worker |
| OUT-004 | SOW-033 OBJ-008 | REQ-001 | AC-002 | VER-002 | Every earlier Codex-only case has a passing cross-harness counterpart |
| OUT-001 | SOW-033 OBJ-008 | REQ-004 | AC-003 | VER-003 | Assigned threads start at or below their assigner's access on every harness |
| OUT-001 | SOW-036 OBJ-008 | REQ-005 | AC-004 | VER-004 | Nested `assign` refused; unidentified subagent calls taken as the parent's |
| OUT-003 | SOW-067 SOW-027 OBJ-006 | REQ-006 REQ-007 | AC-005 | VER-005 | Pre-approved tools run without a prompt where the harness can; the engine answers no prompt |
| OUT-002 | SOW-035 OBJ-008 | REQ-002 REQ-003 | AC-006 | VER-006 | Reports survive a restart, stop after close, and the index holds no message text |
| OUT-003 | SOW-027 OBJ-006 | REQ-006 | AC-007 | VER-007 | The reserved namespace is refused to an application |
| OUT-005 | SOW-027 SOW-033 OBJ-006 OBJ-008 | REQ-008 | AC-008 | VER-008 | Removed items absent; boundary check passes on the corrected structure |
| OUT-004 | SOW-033 OBJ-008 | REQ-009 | AC-009 | VER-009 | Committed replay data equals the adapters' export |
| OUT-004 | SOW-033 OBJ-008 | REQ-009 REQ-010 CLM-001 | AC-010 | VER-010 | The delivering diff, read against CLM-001, the `MustHold` of IF-06 and the recordings |
