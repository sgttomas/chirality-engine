---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-05-02
package_id: PKG-05
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-015, SOW-027, SOW-032, SOW-036, SOW-066, SOW-067, SOW-092, SOW-093, SOW-146]
package_objective_refs: [OBJ-004, OBJ-006, OBJ-008]
---

# Scope of Work — DEL-05-02 Codex on the Tool Plane

## Purpose and Objective Traceability

An application's tools should reach a Codex thread the same way they reach
Claude Code and Antigravity, so that what an application can do does not
depend on the harness. This deliverable gives Codex its application tools over
the stateless MCP tool plane on thread start, resume and fork, keeps them for
Codex subagents with each subagent named as its own caller, and lets an
application say per tool whether a call needs the person's approval, expressed
through each harness's own setting and never answered by the engine. It shows
that no bridge bearer gives authority beyond its session on any harness, and
it removes `dynamicTools` for standard-session application tools.

It serves SOW-015, SOW-027, SOW-032, SOW-036, SOW-066 and SOW-067 under
OBJ-004, OBJ-006 and OBJ-008 (`execution/_Decomposition/DECOMPOSITION.md` §8,
§13 and §14). It carries OBJ-006's check of §5 scenario 2 on each harness.

- **OUT-001** — Codex MCP wiring: `config.mcp_servers.<name>` (`url` and `http_headers`) naming the app-server's endpoint on `thread/start`, `thread/resume` and `thread/fork`, inherited by subagents, with the caller read from `_meta` in MOD-07.
- **OUT-002** — Per-tool approval: an approval field on `AppTool` (IF-03) and a per-tool pre-approval capability flag (IF-13), applied through each harness's own setting.
- **OUT-003** — Codex `mcpServer/elicitation/request` passed through to the person, and the person's answer passed back unaltered.
- **OUT-004** — The SOW-066 examination on each harness: no bridge bearer on disk for Codex and Claude Code, and no authority in an Antigravity session's old bridge header after close and reopen.
- **OUT-005** — Removal of `dynamicTools` for standard-session application tools, with re-recorded Codex frames, regenerated bindings and replay data.

## Deliverable Definition — Ontology

**Terms.**

- *Application tool.* An `AppTool` in an application namespace, served by `mcp::Bridge` (IF-10).
- *Codex MCP wiring.* The `config` override on a Codex JSON-RPC request that names an MCP server by `url` with its bearer in `http_headers`. It is sent in the request and is not written to a file by the engine.
- *Pre-approved tool.* An `AppTool` whose approval field says its call needs no prompt. On Codex `0.174.0` this is `tools.<name>.approval_mode = "approve"` inside `config.mcp_servers.<server>`; a server-level setting does not suffice. On Claude Code `2.1.337` it is `--allowedTools` naming the MCP tool.
- *Per-tool pre-approval capability.* The IF-13 flag by which an adapter declares whether its harness, at its Tested Version, offers a per-tool setting.
- *Elicitation.* Codex's `mcpServer/elicitation/request`, raised before an MCP call under an approval policy that asks (`approvalPolicy="on-request"`). Under `approvalPolicy="never"` Codex calls with no prompt, by its own policy.
- *Stale bridge header.* The bearer the engine gave a closed session's supplier, as that supplier may have kept it.

**Boundary.**

- **CLM-001** — The bridge, per-caller leases and the attribution rule for shared-process and session-bound endpoints are `DEL-05-01`'s; this deliverable connects Codex to them. External MCP servers and their headers are `DEL-05-03`'s. Serving the `chirality` namespace over the tool plane, refusing a nested `assign` from an identified subagent, and pre-approving `chirality` tools are `DEL-02-04`'s. Removing the contained Codex engine and its `dynamicTools` is `DEL-06-01`'s.
- Whether a call is allowed, once admitted, is the application's. Whether a prompt is shown is the harness's, under the approval field the application set.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — On `thread/start`, `thread/resume` in a fresh process and `thread/fork`, the Codex adapter names the app-server's endpoint in `config.mcp_servers` with its bearer in `http_headers`, and the application's tools are discovered and called over MCP after each.
- **REQ-002** — Native subagents keep the application's domain tools on every harness: on Codex, a subagent inherits `config.mcp_servers` and MOD-07 reads the caller from the `_meta.threadId` Codex sends at its Tested Version (which also lets a nested `assign` be refused on Codex); on Claude Code and Antigravity, a subagent's domain-tool call reaches the session-bound endpoint under accepted parent-thread attribution where child identity is absent (`DEL-05-01/AC-004`).
- **REQ-003** — `AppTool` carries a per-tool approval field in IF-03, and IF-13 carries the per-tool pre-approval capability flag. A pre-approved tool runs with no prompt on Codex and Claude Code through the settings the Ontology names. Each adapter declares the flag as its harness's Tested Version offers it; Antigravity's declaration rests on this deliverable's examination of `1.5.22`.
- **REQ-004** — For a tool that is not pre-approved, under an approval policy that asks, Codex's elicitation reaches the person through the API as the harness's own request, and the person's answer reaches Codex unaltered. The engine never answers a prompt itself.
- **REQ-005** — After start, resume, fork and close on Codex and Claude Code, no file in the scratch profile, the project folder or the system temporary folder contains the bridge bearer.
- **REQ-006** — After an Antigravity session is closed and reopened, the bridge header that session kept grants no authority: the endpoint that served it admits nothing, and the endpoint serving the reopened session refuses it.
- **REQ-007** — Standard-session application tools no longer use Codex `dynamicTools`. The `chirality` namespace keeps them until `DEL-02-04` replaces them and the contained engine until `DEL-06-01` removes it, and the assignment replays pass unchanged.
- **REQ-008** — The delivering change names the Codex frames and interface replay data it re-records, regenerates the bindings, and leaves the `interface_data` comparison passing.
- **REQ-009** — On Codex, Claude Code and Antigravity, an application tool is discovered and called during a running turn with the project set, and refused after Stop.
- **REQ-010** — The delivering change updates the wording of `docs/harnesses.md` and the standing in `docs/PRD.md` that it makes untrue.
- **REQ-011** — This deliverable shall perform no act owned by another deliverable: the bridge, leases and attribution rule (`DEL-05-01`), external MCP servers (`DEL-05-03`), the `chirality` namespace on the tool plane, nested-`assign` refusal and `chirality` pre-approval (`DEL-02-04`), and removing the contained Codex engine (`DEL-06-01`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — Codex calls an application tool over MCP after `thread/start`, after `thread/resume` in a fresh app-server, and after `thread/fork`, with each call admitted under the calling thread's lease.
- **AC-002** — A native subagent calls an application domain tool on all three harnesses: on Codex, the handler receives the subagent's own thread (not its parent's); on Claude Code and Antigravity, the subagent's domain-tool call is admitted and reaches the handler under the session's parent-thread attribution (`DEL-05-01/AC-004`).
- **AC-003** — A pre-approved tool runs with no prompt on Codex and on Claude Code; a tool that is not pre-approved still prompts on each; and each adapter's snapshot declares the per-tool pre-approval flag that matches its harness.
- **AC-004** — On Codex under `approvalPolicy="on-request"`, a call to a tool that is not pre-approved raises an elicitation that reaches the person, Codex receives exactly the person's answer, and no elicitation is answered without one.
- **AC-005** — No file written under the scratch profile, the project folder or the temporary folder during start, resume, fork and close on Codex and on Claude Code contains the bearer bytes.
- **AC-006** — The header an Antigravity session was given is refused by the endpoint serving that session after close and reopen, and the closed session's endpoint admits nothing.
- **AC-007** — No standard-session Codex `thread/start`, `thread/resume` or `thread/fork` frame carries an application tool in `dynamicTools`, and the assignment replays pass unchanged.
- **AC-008** — The re-recorded Codex frames and replay data are listed in the delivering pull request, bindings equal a fresh `npm run bindings`, and the `interface_data` comparison passes.
- **AC-009** — §5 scenario 2 holds on Codex, Claude Code and Antigravity: a tool is discovered, called during a turn with the project set, and refused after Stop.
- **AC-010** — An independent reviewer finds the change meets IF-03's, IF-10's and IF-13's `MustHold`, that no engine path answers a supplier prompt, and that it performs no act CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The bearer reaches Codex only in the JSON-RPC request's `config`, never in `config.toml` or another file under the Codex home.
- The approval field is one value per `AppTool`; each adapter maps it to its harness's own setting, and an adapter without one declares the flag false rather than imitating a pre-approval.
- Codex frames are re-recorded at the Tested Version against a local stub model with a scratch Codex home; pull requests replay them, and real-runtime runs are local and at release.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (observes MCP calls and their admitting lease after start, fresh-process resume and fork, on recorded Codex `0.174.0` frames and locally on the real runtime): fails an implementation that omits `config.mcp_servers` on any of the three requests or still serves application tools through `dynamicTools`.
- **VER-002** — AC-002, executable check (observes the handler's received call and caller thread for a domain-tool call originating from a native subagent on Codex, Claude Code and Antigravity): fails an implementation that drops `_meta.threadId` on Codex and attributes to the parent or a default thread, or that fails to expose or admit a native subagent's domain-tool call on Claude Code or Antigravity under `DEL-05-01/AC-004` parent attribution.
- **VER-003** — AC-003, executable check (observes whether a prompt is raised for pre-approved and other tools on Codex and Claude Code, and each adapter's declared flag): fails an implementation that pre-approves at server level on Codex, which still prompts, that answers the prompt itself, or that declares a flag its harness does not honour.
- **VER-004** — AC-004, executable check (observes the elicitation event reaching the API and the exact answer frame written to Codex): fails an implementation that auto-accepts, alters the answer, or swallows the request.
- **VER-005** — AC-005, executable check (observes every file under the scratch profile, project and temporary folders after each step, searched for the bearer bytes): fails an implementation that writes `http_headers` into the Codex home or a Claude Code MCP configuration file.
- **VER-006** — AC-006, executable check (observes the response when the exact header issued to the closed Antigravity session is presented to the reopened session's endpoint and to the closed one's address): fails an implementation that reuses a bearer across sessions or leaves the closed endpoint running; the check presents the header the engine issued, not a fresh guess, so a constant or reused bearer cannot pass it.
- **VER-007** — AC-007, executable check (observes the `dynamicTools` field of every recorded standard-session Codex start, resume and fork frame, and runs the assignment replays): fails an implementation that leaves an application tool in `dynamicTools` or breaks the `chirality` path still carried there.
- **VER-008** — AC-008, comparison with a named reference: the committed replay data against what the current adapters produce from the re-recorded frames (`interface_data`), and the committed bindings against a fresh `npm run bindings`; fails a change that hand-edits replay data or leaves bindings stale.
- **VER-009** — AC-009, executable check (observes discovery, an admitted call with its project during a running turn, and refusal after Stop, on each harness's recorded frames and locally on each real runtime): fails an implementation where any harness lacks the tool, lacks the project, or admits after Stop.
- **VER-010** — AC-010, judgment by the independent reviewer of the delivering pull request: reads the diff against IF-03, IF-10 and IF-13 `MustHold` in `execution/_Decomposition/DECOMPOSITION.md` §12 and against CLM-001, and runs VER-003, VER-004 and VER-006 at the reviewed commit themselves, since approvals and tool permission boundaries are high-consequence.

## Governing Values and Decisions — Axiology

- **AX-001** — *Harnesses are equal.* Better is fewer ways an application's tools reach a harness; the target is one, the tool plane. This is never bought by faking a setting a supplier lacks: a missing per-tool approval is declared, not imitated.
- **AX-002** — *The person answers.* Better is every approval the harness asks for reaching the person unaltered. This is never bought by the engine answering a prompt, however convenient.
- **AX-003** — *Subtraction.* Better is less code: application tools on one contract and the Codex `dynamicTools` path for them deleted. This is never bought by breaking the `chirality` and contained paths that still depend on `dynamicTools` until their own deliverables remove them.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-001 | SOW-027 OBJ-004 OBJ-006 | REQ-001 | AC-001 | VER-001 | Calls admitted after start, fresh-process resume and fork |
| OUT-001 | SOW-032 SOW-036 OBJ-006 OBJ-008 | REQ-002 | AC-002 | VER-002 | Native subagent domain-tool calls work on all three harnesses (subagent thread on Codex; parent attribution on Claude Code and Antigravity) |
| OUT-002 | SOW-067 OBJ-004 OBJ-006 | REQ-003 | AC-003 | VER-003 | No prompt for pre-approved tools on Codex and Claude Code; flags match each harness |
| OUT-003 | SOW-015 SOW-067 OBJ-008 | REQ-004 | AC-004 | VER-004 | The elicitation reaches the person and the answer reaches Codex unaltered |
| OUT-004 | SOW-066 OBJ-006 | REQ-005 | AC-005 | VER-005 | No bearer bytes in any file the run wrote on Codex or Claude Code |
| OUT-004 | SOW-066 OBJ-006 | REQ-006 | AC-006 | VER-006 | The issued Antigravity header is refused after close and reopen |
| OUT-005 | SOW-027 OBJ-006 | REQ-007 | AC-007 | VER-007 | No application tool in `dynamicTools`; assignment replays unchanged |
| OUT-005 | SOW-027 OBJ-004 | REQ-008 REQ-010 | AC-008 | VER-008 | Listed re-recordings; `interface_data` and bindings zero-drift pass |
| OUT-001 | SOW-027 SOW-032 OBJ-004 OBJ-006 | REQ-009 | AC-009 | VER-009 | §5 scenario 2 on each harness |
| OUT-002 | SOW-015 SOW-067 OBJ-008 | REQ-011 CLM-001 | AC-010 | VER-010 | The diff read against IF-03, IF-10, IF-13 and CLM-001, with the decisive checks rerun |
