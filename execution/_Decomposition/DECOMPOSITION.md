# chirality-engine `v0.5.0` — Decomposition

**Package role: Working Surface.** Draft at Checkpoint Group 1 (basis,
normalized scope, vocabulary, objectives, structure signals). Groups 2 and 3
are not prepared.

## 1. Header and basis identity

### Workflow

| Field | Value |
|---|---|
| Workflow | `kind=workflow`, `source=bundled`, `sourceRootId=chirality-root`, `name=software-decomp` (pinned `workflows/index.json` entry) |
| Library | `sgttomas/chirality-library` commit `b5304652a084a574d69338180e8d8aaefe6e823c` (the `AGENTS.md` pin) |
| `DECOMP_ROOT` | `execution/_Decomposition/` |
| Checkpoint records | Git-native: the pull request carries each group's owner words and reviewed commit SHA. No `checkpoint_snapshots/` and no `_LATEST_*` pointers |

### Accepted basis

| Field | Value |
|---|---|
| Path | `docs/PRD.md` |
| Commit | `a21371738b89057f86410938a93537d362d46c77` (merge on `main`); the file there is byte-identical to the examined head `79fabf37d80933275f6730e9c5cdc79272fc2ed8` (blob `0fa8375eeb1382e096d121c779848d314c212858`) |
| Decision record | PR #46, `https://github.com/sgttomas/chirality-engine/pull/46`, §Checkpoint B |
| Owner's words (verbatim, PR #46) | "My only question or feedback would be that I'm not concerned about migration with breakage. There are no downstream users to worry about, so all the impacted project repos can be updated to whatever engine requires of them. Thoughts?" -> "yes everything else is good as written, so with that proposed edit being applied I don't need to review again. You may consider this the checkpoint approval. Make the update and proceed accordingly." |
| Accepted portions | `docs/PRD.md`, whole |
| Shared constraints | Target (`v0.5.0+`) requirements are accepted as direction, not as built. Breaking changes are allowed across engine revisions; no compatibility shims or deprecated forms are kept. The managed-harness shared folder layout (`IF-04`) stays compatible across revisions unless explicitly versioned. macOS on Apple silicon is primary, with clean platform seams for Windows and Linux. The non-goals in §7 are excluded |
| Conditions carried | `OQ-001`–`OQ-005` open at acceptance (see §1 Supporting inputs and §7) |

### Supporting inputs (not the accepted basis)

These refine how accepted requirements are met. Each Scope Item below cites
`docs/PRD.md` as its source; a supporting input appears only in `Notes`.
Structure signals from them create no Scope Item.

**S1. Owner's post-PRD directions (Engine Agent 0 session, 2026-12-04).**

- **S1.1 Managed versions, no special pin.** Codex, Claude Code and
  Antigravity are all managed installs the application offers for download,
  update and rollback. Each has a minimum compatible version and a latest
  tested version used by offline test fixtures; Codex test fixtures move to
  `0.174.0`.
- **S1.2 One stack for contained sessions.** The Codex-only protocol engine in
  `crates/embedded` is retired in `v0.5.0`. Contained sessions run on the
  four-layer stack, and `Anchor` accepts an optional host launch wrapper
  (such as `sandbox-exec`, a cleared environment, a process group) so a
  contained host keeps OS isolation beside digest-verified launch.
- **S1.3 Subagents and tools.** Subagents keep the application's domain MCP
  tools on every harness. For the engine's own `chirality` tools, a nested
  `assign` is refused where the harness identifies a subagent caller (Codex),
  and otherwise the call is routed to the parent thread.
- **S1.4 Dispositions accepted** ("Terrific. Well done. Proceed
  accordingly."):
  - `OQ-003`: the engine core keeps one small local routing index
    (`thread_id -> {harness, project_id, native_session_id, assigned_by,
    closed}`, no transcripts) and a small in-message sender/report mark on
    every harness; each adapter enforces, for its harness, that an assigned
    thread never starts above its assigner's access.
  - `OQ-004`: in-process Rust tools use the engine's stateless `mcp::Bridge`;
    optional application-supplied stateless HTTP MCP servers are wired
    directly to the selected harness with a fresh per-session auth header
    from an application callback. No engine HTTP proxy. No external servers
    in contained sessions.
  - `OQ-005`: adapters declare honest capability flags (`fork`, `steer`,
    settings). Where a harness does not declare mid-turn `steer`, `Send`
    during a running turn is queued and delivered at turn end.

**S2. Wire probes (2026-12-04; scratch profiles, loopback stub models,
unmodified `codex-cli 0.174.0`, `claude 2.1.337`, `agy 1.5.22`).**

- **Codex `0.174.0`.**
  - `config.mcp_servers.<name>` (`url` and `http_headers`) works on
    `thread/start`, on `thread/resume` in a fresh process, and on
    `thread/fork`. A `thread/resume` of an already-loaded thread keeps the
    live MCP connection until the thread is unloaded and reopened.
  - `approvalPolicy="on-request"` emits `mcpServer/elicitation/request`
    (answered `action: "accept"`). `approvalPolicy="never"` calls MCP with no
    prompt.
  - Subagents inherit `mcp_servers`, and Codex sends `_meta.threadId`.
  - With features disabled, every exec, patch, web, agent, goal and image tool
    is removed. Left are `request_user_input` and three read-only
    MCP-resource stubs (`list_mcp_resources`, `list_mcp_resource_templates`,
    `read_mcp_resource`), which `mcp::Bridge` refuses with `-32601`.
- **Claude Code `2.1.337`.**
  - Native subagents are visible on the wire as structured frames:
    `system/task_started`, `system/background_tasks_changed`,
    `parent_tool_use_id` on nested `assistant` frames, `system/task_updated`
    and `system/task_notification`.
  - `--restricted --tools "" --strict-mcp-config` offers only
    `mcp__domain__measure`, an exact match to the catalog.
- **Antigravity `1.5.22`.**
  - `invoke_subagent` is an opaque ACP tool call (`tool_call` `in_progress`,
    then `tool_call_update` `completed`), with no child session ID and no
    nested stream.
  - A restricted named agent (`tools: []` plus `mcpServers`) offers
    `call_mcp_tool`, `list_resources`, `read_resource` and `manage_task`, and
    no file, shell or web tool.

**S3. Contained-host seams observed in `sgttomas/SWBPIPE` at `a47e75ffc9`**
(public; observation only):

- **(a) Launch.** The host launches through `sandbox-exec` with a
  deny-by-default profile, a cleared environment, a process group and a fork
  observer.
- **(b) MCP inside the sandbox.** A second loopback port serves stateless
  HTTP MCP inside the deny-by-default sandbox, with the bearer passed on
  stdin.
- **(c) Provider relay.** A host loopback relay inspects the tool offers sent
  to the model.
- **(d) Frame prescan.** Before the engine parses a frame, the whole raw frame
  is scanned lexically: at most 128 KiB, valid UTF-8, no duplicate decoded
  JSON keys, no number tokens that lose precision.

**S4. Existing structure and completed pilot.**
`execution/PRODUCT_STRUCTURE.md` at `a213717` is provisional. It holds
`MOD-01`–`MOD-06`, `IF-01`–`IF-12` and the completed `PKG-01`
(`DEL-01-01`–`DEL-01-03`, `SOW-001`–`SOW-008`, `OBJ-001`–`OBJ-003`).

### Stable ID continuation

`PKG-01`, `DEL-01-01`–`DEL-01-03`, `SOW-001`–`SOW-008`, `OBJ-001`–`OBJ-003`,
`MOD-01`–`MOD-06` and `IF-01`–`IF-12` keep their meaning. This decomposition
numbers new Scope Items from `SOW-009` and new Objectives from `OBJ-004`.
New Packages, Deliverables, Modules and Interfaces are proposed at Group 2.

## 2. Vocabulary Map

| CanonicalTerm | Synonyms | Notes |
|---|---|---|
| Harness | supplier runtime, agent runtime, CLI | The supplier's unmodified program: Codex app-server, Claude Code `claude`, Antigravity `agy acp`. Another project owns it (`MOD-06`) |
| Adapter | harness adapter, native adapter | Engine code that speaks one harness's wire beneath the core. In `v0.4.0` Codex is not an adapter: it is the core |
| Engine Core | harness-agnostic core, core | Owns projects, threads, turns, the numbered event stream, workflows and the person's part (`REQ-010`). Not the Codex session of `v0.4.0` |
| Desktop Kit | optional parts | The Tauri adapter (`crates/tauri`) and `@chirality/engine-ui` (`packages/ui`). Optional; the Engine Core does not depend on them |
| Managed Install | managed harness | A harness installed by the person into the shared folder (`IF-04`): Install, Ready, Update, Cancel, Roll back, and Apply for Codex |
| `path_override` | named executable | Rust-only: a host names a harness executable. Not managed, and not offered in the standard interface (`REQ-006`) |
| Minimum Version | floor, minimum compatible version | The oldest release a Managed Install accepts |
| Tested Version | reference version, latest tested version | The release offline test fixtures and recorded transcripts are taken at. Replaces "the Codex pin" as a user-facing idea (S1.1) |
| Pin | Codex pin, `CODEX_MINIMUM` | `v0.4.0` term: the single Codex revision the engine treats as special. Retiring as a user-facing idea; see §7 `G1-02` |
| `Anchor` | digest-anchored launch, `probe` | Opens an executable once, checks its digest and runs exactly the file it hashed (`IF-01`, `REQ-004`) |
| Host Launch Wrapper | launch wrapper | An optional host-supplied wrapper (for example `sandbox-exec`, cleared environment, process group) applied to an `Anchor` launch (S1.2) |
| Stateless Streamable HTTP MCP | MCP tool plane, stateless MCP | The one tool contract: `POST /mcp`, JSON responses, no SSE, no stdio child processes (`REQ-007`) |
| `mcp::Bridge` | bridge | The engine's loopback endpoint serving in-process Rust tools under a `TurnLease` (`IF-10`). One server of the contract, not the contract |
| External MCP Server | application-supplied MCP server | An application's own stateless HTTP MCP server, wired directly to the harness; the application owns its auth |
| Tool Namespace | namespace | A named tool set in a session; `0..N` per session; `chirality` is reserved (`REQ-009`) |
| `TurnLease` | admission lease | Admits tool calls only while a turn runs; withdrawn on Stop, completion and shutdown (`REQ-008`) |
| Dynamic Tools | Codex `dynamicTools` | Codex-only `v0.4.0` way of giving tools on `thread/start`; replaced by the MCP contract (`REQ-007`) |
| Standard Session | desktop session | A session on a person's desktop with the harness's own approvals and tools |
| Contained Session | strict session, embedded session | A session under a host's catalog-only policy, bounded memory and one `TerminationCause` (`REQ-017`). A mode of every adapter in the target; a separate Codex engine (`crates/embedded`) in `v0.4.0` |
| Contained Host | strict host | An application that owns launch, admission, OS sandboxing and domain authorization (§2), for example `SWBPIPE` |
| Thread Assignment | assignment, `chirality` tools | One engine thread assigning work to another engine thread, possibly on another harness (`REQ-015`, `IF-06`) |
| Native Subagent | subagent | A child agent the harness itself starts inside one thread. Not an engine thread; shown under its parent where the supplier exposes it (`REQ-016`) |
| Routing Index | assignment index | The engine's small local record of which thread runs where and who assigned it; never transcripts (S1.4 `OQ-003`) |
| Capability Flag | declared capability | What an adapter declares its harness offers (`fork`, `steer`, settings); the interface offers actions by it (`REQ-011`) |
| Queued Send | queued delivery | `Send` during a running turn on a harness without `steer`, delivered at turn end (S1.4 `OQ-005`) |
| Baseline / Target | built / direction | PRD standing: Baseline is built in `v0.4.0`; Target is `v0.5.0+` direction, not evidence |

## 3. Structured Scope of Work (SSOW)

Provenance: `SOW-001`–`SOW-008` and `OBJ-001`–`OBJ-003` belong to the
completed `PKG-01` verification gate, held in `execution/PRODUCT_STRUCTURE.md`
§3. They are not restated here. `v0.5.0` scope begins at `SOW-009`.

`SourceRef` cites `docs/PRD.md` at `a213717`. `Sx` in Notes cites a supporting
input in §1.

### Engine Core and API

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-009 | IN | A harness-agnostic core owns projects, threads, turns, the numbered event stream, workflows and the person's part; Codex, Claude Code and Antigravity are adapters beneath it and none is privileged in the core | REQ-010; §3 layers 3–4; Goal 4 | Inverts the `v0.4.0` shape where Codex is the core |
| SOW-010 | IN | The engine keeps one typed Rust API with no dependency on an application or UI framework, and the interface's TypeScript types stay generated from it | REQ-001; Goal 3 | Baseline kept through the restructure |
| SOW-011 | IN | A thread's harness, models and settings are chosen at creation and survive a change of default and a restart; each harness starts independently, so an absent executable, sign-in need or start failure affects only that harness | REQ-002 | Baseline kept under the new core |
| SOW-012 | IN | Every event is numbered and every snapshot and thread read carries its last number, so a gap is detected and repaired by reading again, on every adapter | REQ-014 | Baseline kept |
| SOW-013 | IN | The engine writes no durable copy of transcripts; history is loaded from the supplier when a thread opens and the live conversation is held in memory | REQ-014; §7 | Baseline kept on all three adapters |
| SOW-014 | IN | Workflows are discovered in the folders the application names each time they are asked for, shown with name, summary and source, and picked into a message on every harness | REQ-013; Goal 2 | Baseline kept |
| SOW-015 | IN | Approvals and questions are the harness's own, passed straight to the person and answered through the API, on every harness | REQ-012 | Baseline kept |
| SOW-016 | IN | Each adapter declares its harness's capabilities (at least `fork`, mid-turn `steer` and supplier settings), and the interface offers each action by the selected harness's declaration; no capability or event is faked | REQ-011; Goal 4 | S1.4 `OQ-005` |
| SOW-017 | IN | Where a harness does not declare mid-turn `steer`, a message sent during a running turn is queued and delivered when the turn ends | REQ-011 (Target fallback policy); §9 `OQ-005` | S1.4 `OQ-005`. See `G1-03` |

### Managed harnesses and verified launch

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-018 | IN | Each harness is a Managed Install in the shared folder with Install, Ready, Update, Cancel and Roll back (and Apply for Codex's pending restart), running work undisturbed, nothing bundled, nothing found on `PATH`, nothing downloaded unasked, and a failed or cancelled update leaving the working version | REQ-003; §3 layer 1 | Baseline kept |
| SOW-019 | IN | Releases are the supplier's unmodified official ones, checked against the published checksum and a version probe | REQ-003 | Baseline kept |
| SOW-020 | IN | Each harness has a Minimum Version and a Tested Version, and no harness is presented to the person as a special pinned install | REQ-003; Goal 4; §8 Supplier protocols | S1.1. See `G1-02`, `G1-06` |
| SOW-021 | IN | The managed-harness shared folder layout stays compatible across engine revisions unless a change is explicitly versioned | §6 Shared folder | `IF-04`, frozen |
| SOW-022 | IN | Every harness launch goes through `Anchor`: nothing runs before its digest is checked, the file hashed is the file run, and where a platform cannot establish that, the launch fails with a typed error | REQ-004 | Baseline kept |
| SOW-023 | IN | A host can give `Anchor` a Host Launch Wrapper (for example `sandbox-exec`, a cleared environment, a process group) so a contained host keeps OS isolation beside digest-verified launch | REQ-017; §2 Contained hosts ("own process launch … OS sandboxing"); REQ-004 | S1.2; S3(a) |
| SOW-024 | IN | Supplier authentication and profiles belong to the supplier runtime; the engine never enters, reads or stores a credential | REQ-005 | Baseline kept |
| SOW-025 | IN | In Rust only, a host may name a harness executable (`path_override`); it is not managed and the standard interface has no such mode | REQ-006 | Baseline kept |
| SOW-026 | IN | Each supplier starts in its own process group, and when the engine stops it or it dies, the group is ended while the supplier is still unreaped, where the OS allows | REQ-021 | Target |

### MCP tool plane

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-027 | IN | An application's tools reach Codex through the same Stateless Streamable HTTP MCP contract as Claude Code and Antigravity, and Codex dynamic tools are retired | REQ-007; §3 layer 2; §9 `OQ-001` | S2 Codex. See `G1-01` |
| SOW-028 | IN | The MCP endpoint's conditions hold on every harness: loopback only; a bearer private to one supplier process or session, compared in constant time, registered only with that supplier and kept out of formatting, logs and engine persistence; discovery before the first prompt; calls admitted only under an active `TurnLease`; authority withdrawn on Stop, completion and shutdown; bounded payloads, concurrency and time; reused request IDs refused; raw arguments readable by the host | REQ-008 | Baseline on Claude Code and Antigravity; extends to Codex with SOW-027 |
| SOW-029 | IN | A session carries `0..N` Tool Namespaces over the one contract (application namespaces, External MCP Servers, the engine's `chirality` namespace), and an application cannot take a reserved namespace | REQ-009 | Target; reserved-namespace check is Baseline |
| SOW-030 | IN | External MCP Servers are wired directly to the selected harness with a fresh per-session auth header from an application callback, and are not offered in contained sessions | REQ-009; REQ-018; §9 `OQ-004` | S1.4 `OQ-004` |
| SOW-031 | IN | Every admitted tool call reaches its handler with the calling thread, turn and project on every harness, and the application keeps custody of admitted work if the caller goes away | REQ-018 | Target: project always set, including on Codex |
| SOW-032 | IN | Native Subagents keep the application's domain tools on every harness | REQ-007; REQ-018; Goal 4 | S1.3; S2 Codex inheritance |

### Assignment and subagents

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-033 | IN | One thread can assign work to another, message it, list and read threads, and close the assignment, whichever harnesses the two threads run | REQ-015; §5 scenario 4 | Target across harnesses |
| SOW-034 | IN | An assigned thread never starts above its assigner's access level on any harness, and reaches a higher level only through the harness's own permission request | REQ-015 | S1.4 `OQ-003`: enforced by each adapter |
| SOW-035 | IN | The engine keeps only the routing metadata assignment needs (harness, project, native session ID, assigner, closed), with no transcripts, plus an in-message sender/report mark, on every harness | REQ-015; §7 (no second store); §9 `OQ-003` | S1.4 `OQ-003` |
| SOW-036 | IN | A nested `assign` from a Native Subagent is refused where the harness identifies the subagent caller, and otherwise the call is attributed to the parent thread | REQ-015; REQ-016 | S1.3; S2 Codex `_meta.threadId` |
| SOW-037 | IN | Where a supplier exposes subagents, each is shown under the thread that started it, read and followed live, and stoppable, showing only what the supplier exposes | REQ-016; REQ-011; §9 `OQ-002` | S2: structured on Claude Code; opaque tool call on Antigravity. See `G1-01` |

### Contained sessions

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-038 | IN | A contained host can run a session on any harness over its own launch and transport, with digest-verified launch, a strict catalog-only policy that ends the session on anything outside the catalog, memory reserved up front and never grown, typed refusals and item classes, and one terminal cause with fixed precedence readable after close | REQ-017; §5 scenario 3; §3 layer 3 | Target on all three. See `G1-07` |
| SOW-039 | IN | Contained sessions run on the same core, launch, tool plane and adapters as standard sessions, and the separate Codex-only contained engine is removed | REQ-017; §3 layer 3; §6 Breaking changes | S1.2. Removes `IF-02` in its present form; see `G1-04` |

### Desktop Kit

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-040 | IN | The Tauri adapter carries one `engine:<method>` command per IPC-callable engine operation, and every event with its mark | REQ-019 | Baseline kept as operations change |
| SOW-041 | IN | The interface package's parts (`EngineClient`, store hooks, `ItemView`, approvals and questions, the `Harnesses` manager) work inside an application's own layout, `StandardLayout` composes them, and the parts use nothing the engine does not expose | REQ-019; §2 Standalone domain applications; §5 scenario 2 | Baseline kept |
| SOW-042 | IN | From inside an application, a person with no harness installs one with progress and Cancel, signs in through that supplier, adds a project, updates and rolls back without disturbing running turns, applies Codex's pending restart when nothing runs, and finds every thread where it was after quitting | §5 scenario 1; REQ-003 | Must hold on each harness |
| SOW-043 | IN | A person can fork a thread at a message where the harness declares `fork`, and review the agent's changes as diffs | §5 scenario 4; REQ-011 | Baseline on Codex; other harnesses by capability (SOW-016) |

### Test fidelity

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-044 | IN | For each harness, engine tests run that supplier's real runtime against a local stub model with scratch profiles, and the interface's tests replay data the engine produced from those runs | REQ-020; §5 scenario 5; Goal 5 | Target for target capabilities |
| SOW-045 | IN | Each harness has recorded test data taken at its Tested Version, and moving a Tested Version re-records that data (Codex to `0.174.0`, with protocol types regenerated) | REQ-020 (formal reference-version qualification); §8 Supplier protocols | S1.1 |

### Code quality and platform

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-046 | IN | Engine and interface modules stay under about 600 lines and each does one job | Goal 5; §7 | Condition on all `v0.5.0` code |
| SOW-047 | IN | The set of IPC-callable engine operations is declared once, and the Tauri commands, their permission set and the interface client cannot disagree with it | REQ-019; REQ-001; Goal 5; §7 (hand-shaped data) | Grounded in Goal 5 generally. See `G1-05` |
| SOW-048 | IN | Boundaries between engine parts are held by the compiler or build graph (crate or visibility boundaries) wherever they can be | Goal 5 (typed boundaries); §7 (one module doing several jobs) | Grounded in Goal 5 generally. See `G1-05` |
| SOW-049 | IN | Platform seams (`Anchor`, process lifecycle, paths) stay clean so Windows and Linux can follow without redesign, with macOS on Apple silicon primary | §6 Platform | — |

### Excluded

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-050 | OUT | Windows and Linux as built and qualified targets in `v0.5.0` | §6 Platform | Seams only (SOW-049) |
| SOW-051 | OUT | Any application's own domain, interface, authorization or release | §1 Out of scope | — |
| SOW-052 | OUT | Compatibility shims or deprecated forms kept across engine revisions | §6 Breaking changes | `IF-04` excepted (SOW-021) |
| SOW-053 | OUT | An engine HTTP proxy in front of External MCP Servers | §9 `OQ-004` | S1.4 `OQ-004` |
| SOW-054 | OUT | Explanatory text, warnings and disclosures the person did not ask for | §7 | — |
| SOW-055 | OUT | A records store, ledger, or second store of conversations a harness already keeps | §7 | — |
| SOW-056 | OUT | A permission or trust model of the engine's own on top of a harness's | §7 | — |
| SOW-057 | OUT | State words and counters the person has to interpret | §7 | — |
| SOW-058 | OUT | Requirements, tests or reviews about the wording of the interface | §7 | — |
| SOW-059 | OUT | Hand-shaped data between engine and interface | §7 | Held positively by SOW-010 |
| SOW-060 | OUT | Stages, staleness tracking, or a declared workflow position in the engine | §7 | — |
| SOW-061 | OUT | A standalone daemon, CLI or network-service mode of the engine | §7 | — |
| SOW-062 | OUT | Applications hosted inside another application | §7 | — |

### Unresolved

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-063 | TBD | Whether the engine scans each whole raw frame lexically (size, UTF-8, duplicate keys, precision-losing numbers) before parsing it in contained sessions, or the host keeps that check | REQ-017; §2 Contained hosts | S3(d). The PRD is silent; awaits the contained host's own choices |
| SOW-064 | TBD | Whether contained sessions support a tool endpoint reachable inside a host's deny-by-default sandbox with the bearer passed by the host (for example on stdin), or the host keeps that | REQ-017; REQ-008; §2 Contained hosts | S3(b) |
| SOW-065 | TBD | Whether the engine has any part in inspecting the tool offers a harness sends to its model, or that stays with the host | REQ-017; §2 Contained hosts | S3(c) |
| SOW-066 | TBD | Whether a harness keeping the per-session MCP bearer in its own session files is acceptable under the bearer's privacy condition | REQ-008; REQ-005 | Codex `0.174.0` `http_headers` persistence not yet checked. See `G1-08` |
| SOW-067 | TBD | Whether calls to an application's domain tools in a standard session prompt the person according to the harness's approval policy, or are approved per server ahead of time | REQ-012; REQ-018 | S2: Codex `on-request` elicits per call; per-server approval configuration not yet checked. See `G1-08` |

## 4. Objectives

| ObjectiveID | Statement | Success condition | Source | Scope Items (best effort) |
|---|---|---|---|---|
| OBJ-004 | Harnesses are equal | The same engine scenarios pass on each adapter. The core names no harness. Differences are only where a capability flag says the supplier lacks it | Goal 4; REQ-010; REQ-011 | SOW-009, SOW-011–SOW-017, SOW-037 |
| OBJ-005 | First use and harness lifecycle work | §5 scenario 1 holds for each of the three harnesses, from no harness installed to update, roll back, Apply and restart | §5.1; REQ-003; REQ-004 | SOW-018–SOW-022, SOW-024–SOW-026, SOW-042 |
| OBJ-006 | A standalone domain application's tools work on every harness | §5 scenario 2 holds: tools are discovered and called on a thread of each installed harness, admitted only during a running turn and refused after Stop, with thread, turn and project on every call | §5.2; REQ-007–REQ-009; REQ-018 | SOW-027–SOW-032, SOW-041 |
| OBJ-007 | Contained sessions work on every harness on one stack | §5 scenario 3 holds on each harness, on the unified stack, with no separate contained engine left | §5.3; REQ-017 | SOW-023, SOW-038, SOW-039 |
| OBJ-008 | Workflow and assignment work across harnesses | §5 scenario 4 holds: a workflow is picked, approvals are answered, diffs are reviewed, forks follow capability, and a thread on one harness assigns, messages, reads and receives a report from a thread on another | §5.4; Goal 2; REQ-013; REQ-015; REQ-016 | SOW-014–SOW-017, SOW-033–SOW-037, SOW-043 |
| OBJ-009 | Tests reflect what each harness really sends | §5 scenario 5 holds for each harness at its Tested Version | §5.5; REQ-020; Goal 5 | SOW-044, SOW-045 |
| OBJ-010 | The engine is embeddable and the code is exemplary | One typed API with generated bindings and a passing consumer check. Modules within size. Boundaries held by compiler or check. One declaration per IPC operation | Goals 3, 5; REQ-001; REQ-019; §6; §7 | SOW-010, SOW-040, SOW-046–SOW-049 |

Each `IN` Scope Item maps to at least one Objective. Each Objective maps to
Scope Items.

## 5. Work-domain signals (source-grounded, pre-Package)

These are cohesive areas of work implied by the scope. They are not
Packages.

- **Core inversion.** Moving projects, threads, turns, events, workflows and
  the person's part out of the Codex session into a harness-agnostic core
  (SOW-009–SOW-017).
- **Managed harnesses and launch.** Version floors and Tested Versions for
  three equal Managed Installs, `Anchor` with a Host Launch Wrapper, and
  process-group lifecycle (SOW-018–SOW-026).
- **Tool plane.** Moving Codex from dynamic tools to stateless MCP, `0..N`
  namespaces, External MCP Servers, and the project on every call
  (SOW-027–SOW-032).
- **Orchestration.** Cross-harness assignment, the Routing Index, the access
  ceiling per adapter, and subagent visibility and nesting (SOW-033–SOW-037).
- **Containment.** Contained mode in each adapter and retirement of the
  separate Codex contained engine (SOW-038, SOW-039; TBD SOW-063–SOW-065).
- **Desktop Kit.** IPC commands and the interface parts following the new
  API, first use and lifecycle in the interface, and one declaration of IPC
  operations (SOW-040–SOW-043, SOW-047).
- **Test fidelity.** Per-harness real-runtime tests, recorded data at Tested
  Versions, and Codex `0.174.0` (SOW-044, SOW-045).
- **Structure and gate.** Module size, compiler-held boundaries and platform
  seams (SOW-046, SOW-048, SOW-049).

## 6. Product structure signals (source-grounded, pre-design)

These are signals only. Modules, Interfaces and Allocation are proposed at
Group 2.

### Runtimes and processes

- Rust library `crates/engine` in the application's host process (PRD §1).
- Rust library `crates/embedded` today: `Anchor` and the Codex contained
  engine (`IF-01`, `IF-02`).
- Tauri desktop host, `crates/tauri` (PRD §1; `IF-07`).
- TypeScript/React webview, `packages/ui` (PRD §1; `IF-08`).
- One supplier child process per harness, or per session for Claude Code and
  Antigravity (PRD §3 layer 1; `IF-09`, `IF-11`, `IF-12`).
- A loopback HTTP MCP listener per supplier process or session (`IF-10`;
  REQ-008).
- For an External MCP Server, the application's own process (REQ-009).

### Trust and containment boundaries

- **Launch.** The digest-anchored `Anchor` (REQ-004). Containment from the host
  around launch (S1.2, S3(a)).
- **Tool admission.**
  - Loopback only, with a per-process or per-session bearer compared in
    constant time.
  - `TurnLease` admission.
  - The host may read raw arguments: `start_raw` (REQ-008; `IF-10`).
  - In contained sessions, a whole-frame prescan before parsing (S3(d);
    TBD SOW-063).
- **Credentials.** Credentials and profiles are owned by the supplier
  (REQ-005).
- **Access ceiling.** The assigner's access is the ceiling for an assigned
  thread (REQ-015; `IF-06`).
- **Catalog.** Contained sessions are limited to the catalog (REQ-017).
- **The PRD is silent** on how a strict catalog-only policy treats the tools
  each supplier keeps after restriction (S2; `G1-07`).

### Public contracts and stored formats

- **Defined interfaces.** `IF-01`–`IF-12` in `execution/PRODUCT_STRUCTURE.md`
  §2.
- **Frozen shared folder.** `IF-04` (shared folder) is frozen (PRD §6).
- **IPC commands.** `IF-07` names one set in four places:
  `crates/tauri/src/commands.rs`, `COMMANDS` (28) in
  `crates/tauri/src/lib.rs`, `crates/tauri/permissions/engine.toml` and
  `packages/ui/src/engine/commands.ts`.
- **Package exports.** `IF-08` is the export set of `@chirality/engine-ui`.
- **MCP bridge.** `IF-10` is `mcp::Bridge`.
- **Retiring interfaces.**
  - `IF-02` (`EmbeddedEngine` and related) is the contract SOW-039 retires.
  - `IF-09` is defined as `external:codex-0.171.0`; SOW-045 moves it.
  - `IF-05` (`EngineHooks`) is the extension point that SOW-009 and SOW-033
    reshape.
- **Engine stored state.** The PRD names no new stored format.
  - `harness-threads.json` (native adapters' thread index,
    `crates/engine/src/harness/index.rs`) is engine state. It already holds
    routing data (harness, native ID, project, settings) and no history.
  - The Routing Index (SOW-035) is new engine state.
  - Whether either is a published layout is a Group 2 question.

### Stated architecture and dependency direction

PRD §3 states four layers:

1. managed harnesses and verified launch;
2. the stateless MCP tool plane;
3. symmetric adapters, standard and contained;
4. the harness-agnostic core and the optional Desktop Kit.

The core must not privilege a harness (REQ-010). The engine depends on no
application or UI framework (REQ-001). The Desktop Kit is optional (§1). The
PRD does not state a full order among layers 2–4; Group 2 proposes it.

### Parts another project owns

`MOD-06`: Codex app-server, Claude Code `claude` and Antigravity `agy acp`,
each at its Tested Version (`IF-09`, `IF-11`, `IF-12`). The engine changes
none of them.

### Observed structure of `v0.4.0` (at `a213717`)

Sources: `execution/PRODUCT_STRUCTURE.md` and sampled code.

- **Present parts.**
  - `MOD-06` is external.
  - `MOD-01` is `crates/embedded`: `Anchor` plus the Codex contained engine.
  - `MOD-02` is `crates/engine`: the Codex core, native adapters, `mcp`,
    managed installs and the API.
  - `MOD-03` is `crates/engine/src/assignment`.
  - `MOD-04` is `crates/tauri`.
  - `MOD-05` is `packages/ui`.
  - Order: `MOD-06 -> MOD-01 -> MOD-02 -> MOD-03 -> MOD-04 -> MOD-05`.
- **Dependency against the order.** `crates/engine/src/lib.rs` constructs
  `assignment::Assignments` (`MOD-02 -> MOD-03`). This is a recorded
  departure. It is held by `layering_tests` and by a JavaScript
  core-layering scan in `.github/scripts/safety-scan.mjs`, not by the
  compiler.
- **Collisions and duplicated declarations.**
  - **`IF-07` command lists.** The 28-command list is kept by hand in four
    files across `MOD-04` and `MOD-05`.
  - **`MOD-02` contents.** `MOD-02` combines several things that could change
    independently: the Codex session, the native adapters, the MCP bridge
    and managed installs. Its depth note in `PRODUCT_STRUCTURE.md` §3 says
    so.
  - **`MOD-01` contents.**
    - `MOD-01` mixes `Anchor`, which every launch uses, with a Codex-only
      contained state machine.
    - `crates/engine` uses only `embedded::probe` (`Anchor`, `Pipe`,
      `SpawnSpec`) from it, plus a re-export.
- **Responsibilities implemented twice.**
  - **Application tools.** Codex `dynamicTools` (`crates/engine/src/protocol.rs`,
    `tools.rs`) and `mcp::Bridge` (Claude Code, Antigravity) both carry
    application tools.
  - **Codex wire handling.** There is a Codex wire client in `crates/engine`
    and a separate Codex wire state machine in `crates/embedded/src/wire.rs`.
  - **Thread listing.** Native threads are listed from
    `harness-threads.json`, but Codex threads are listed with
    `thread/list` (`crates/engine/src/threads.rs`).
- **A boundary policed only by a custom parser.** Module ownership and
  layering are checked by JavaScript source scanners: `boundary-check.mjs`,
  `safety-scan.mjs`, `product-structure.mjs` and `rust-modules.mjs`.
  Together `.github/` holds about 6,900 lines.
  - The `MOD-03` boundary inside the `crates/engine` crate cannot be held by
    the build graph today. Group 2 judges whether a crate or visibility
    boundary should replace the scan (`product-structure.md` §Depth, "A
    boundary policed only by a custom parser").
- **Test data.** Recorded transcripts exist only for Codex
  (`crates/engine/fixtures/codex`, `crates/embedded/fixtures/codex`). Claude
  Code and Antigravity are exercised live against loopback models
  (REQ-020).
- **Stewards.** No Package stewards `MOD-01`–`MOD-06` yet
  (`PRODUCT_STRUCTURE.md` §1 Open issues). Stewards are assigned at Group 2
  from scope-derived Packages, not from crates.

## 7. Open issues and remaining micro-checks (Group 1)

| ID | Issue | Bears on | Proposed handling |
|---|---|---|---|
| G1-01 | PRD §9 still marks `OQ-001` (Codex on stateless MCP) and `OQ-002` (subagent visibility) open. S2 gives the evidence, but no owner decision on them is on record | SOW-027, SOW-032, SOW-036, SOW-037 | Owner closes both at Checkpoint Group 1, or says what remains |
| G1-02 | The PRD and the code disagree with S1.1. REQ-020 says "pinned or reference supplier runtime"; `IF-09` is `external:codex-0.171.0`; `docs/harnesses.md` §Reference versions names a Codex pin; `AGENTS.md` lists "Codex supplier pin" as high-consequence. Per `AGENTS.md`, the PRD needs changing | SOW-020, SOW-045 | A follow-on PRD/`AGENTS.md` edit outside this decomposition, or the owner says S1.1 governs until then |
| G1-03 | `OQ-003`–`OQ-005` were decided after acceptance (S1.4), and PRD §9 still marks them open. This decomposition carries them as supporting inputs, not as basis | SOW-016, SOW-017, SOW-030, SOW-034, SOW-035, SOW-053 | Owner confirms they are carried this way, or asks for a PRD amendment first |
| G1-04 | Retiring `crates/embedded`'s contained engine removes `IF-02`. `IF-01` (`Anchor`) is defined in `crates/embedded/src/probe.rs`, so `Anchor` needs a new home. `SWBPIPE` consumes `IF-02` at a pinned revision, and §6 allows the break | SOW-022, SOW-023, SOW-039 | Group 2 places `Anchor` and the removal order. `SWBPIPE`'s migration timing is its own |
| G1-05 | SOW-047 and SOW-048 rest on Goal 5 and §7 in general, not on a numbered requirement | SOW-047, SOW-048 | Owner confirms `IN`, or makes them `TBD` |
| G1-06 | Minimum Versions for Claude Code and Antigravity are not recorded (`docs/harnesses.md`: "Recorded at qualification"). The probes ran `claude 2.1.337` and `agy 1.5.22` | SOW-020, SOW-045 | Micro-check: record the floors and Tested Versions before Group 2 Deliverables name them |
| G1-07 | The PRD does not say how "strict catalog-only" treats tools a supplier keeps after restriction (Codex: `request_user_input` and three MCP-resource stubs; Antigravity: `list_resources`, `read_resource`, `manage_task`, `call_mcp_tool`) | SOW-038 | Owner states the rule, or Group 2 carries it as a `TBD` examination |
| G1-08 | Two micro-checks are still owed: whether Codex `0.174.0` writes `http_headers` into its session files, and whether it offers per-server MCP approval configuration. Also, how a fresh per-session header behaves when an already-loaded thread is resumed and keeps its live MCP connection | SOW-066, SOW-067, SOW-028, SOW-030 | Probe against `0.174.0` with a scratch profile before Group 2 |
| G1-09 | SOW-063–SOW-065 depend on choices the contained host has not written | SOW-063, SOW-064, SOW-065 | Stay `TBD`; each takes a Package home at Group 2 |

## 8. Companion Inventory

| File | Package role | Description |
|---|---|---|
| `execution/_Decomposition/DECOMPOSITION.md` | working surface | This document |

At Group 1 there are no companion files. `ScopeLedger.csv`, `Deliverables.csv`
and `ContextBudgetQA.csv` (authoritative companion registers) are authored in
Group 2 preparation.

## 9. Group 2 and Group 3 sections

- Packages: [Pending Checkpoint Group 1]
- Deliverables: [Pending Checkpoint Group 1]
- Scope Ledger: [Pending Checkpoint Group 1]
- Coverage & Telemetry: [Pending Checkpoint Group 1]
- Context Budget QA: [Pending Checkpoint Group 1]
- Examination and Integrated Path: [Pending Checkpoint Group 1]
- Product Structure: [Pending Checkpoint Group 1]
- Interface Register: [Pending Checkpoint Group 1]
- Allocation: [Pending Checkpoint Group 1]
- Decision Log / Change Log: [Pending Checkpoint Group 1]
- Final audit (Group 3): [Pending Checkpoint Group 2]
