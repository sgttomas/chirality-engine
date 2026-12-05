# chirality-engine `v0.5.0` — Decomposition

**Package role: Working Surface.** Draft at Checkpoint Group 2.
- **Group 1** (basis, scope, vocabulary, objectives, structure signals) was
  accepted at `edc0abcc84b7ad7847323ccedf6303fd18ce7bbf` (PR #47).
- **Group 2** (Packages, Deliverables, product structure, coverage,
  examination) is proposed below.
- **Group 3** is not prepared.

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

**S2a. Micro-checks after Group 1 (2026-12-04, same conditions).**

- **Codex `0.174.0`:**
  - No file under `CODEX_HOME` contains the MCP bearer or port.
  - Under `approvalPolicy="on-request"`, a per-tool
    `tools.<name>.approval_mode = "approve"` in `config.mcp_servers.<server>`
    runs the call with no elicitation. Server-level settings still prompt.
- **Claude Code `2.1.337`:** offers `--fork-session`.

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
| Harness Ports | adapter trait, `HarnessAdapter`, `HarnessInstalls` | The core's in-process contract to adapters and managed installs (`IF-13`, Group 2). The core reaches harnesses only through it |
| Coupled core | — | Deliverables whose shared interfaces are decided together and examined by one shared check (contract glossary) |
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
| SOW-066 | IN | Each adapter passes the per-session MCP bearer to its harness in a way that harness does not write to disk, checked at each Tested Version | REQ-008; REQ-005 | TBD at Group 1; set IN at Group 2 (D-02). G1-08: Codex `0.174.0` writes no bearer or port under `CODEX_HOME` |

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
| SOW-067 | TBD | Whether calls to an application's domain tools in a standard session prompt the person according to the harness's approval policy, or are approved per tool ahead of time | REQ-012; REQ-018 | G1-08: Codex `0.174.0` per-tool `tools.<name>.approval_mode = "approve"` runs the call with no prompt under `on-request`; server-level settings still prompt. Proposal in `G2-01` |

## 4. Objectives

| ObjectiveID | Statement | Success condition | Source | Scope Items (best effort) |
|---|---|---|---|---|
| OBJ-004 | Harnesses are equal | The same engine scenarios pass on each adapter. The core names no harness. Differences are only where a capability flag says the supplier lacks it | Goal 4; REQ-010; REQ-011 | SOW-009, SOW-011–SOW-017, SOW-037 |
| OBJ-005 | First use and harness lifecycle work | §5 scenario 1 holds for each of the three harnesses, from no harness installed to update, roll back, Apply and restart | §5.1; REQ-003; REQ-004 | SOW-018–SOW-022, SOW-024–SOW-026, SOW-042 |
| OBJ-006 | A standalone domain application's tools work on every harness | §5 scenario 2 holds: tools are discovered and called on a thread of each installed harness, admitted only during a running turn and refused after Stop, with thread, turn and project on every call | §5.2; REQ-007–REQ-009; REQ-018 | SOW-027–SOW-032, SOW-041, SOW-066 |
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

## 7. Packages

Packages are drawn from the work domains in §5. `PKG-01` keeps its
accepted domain and takes the two gate items that `v0.5.0` adds.

| PackageID | Name | ScopeDescription | Inclusion | Exclusion |
|---|---|---|---|---|
| PKG-01 | Verification Gate & Boundary Enforcement | The checks that hold the product's boundaries on every pull request | Gate steps, boundary and size checks, gate attacks | Product code; live supplier tests (SOW-008) |
| PKG-02 | Engine Core & Orchestration | The harness-agnostic core and what it decides: projects, threads, turns, events, workflows, the person's part, capabilities, routing and assignment | Core API and rules; routing index; cross-harness assignment | Supplier wire; installs; tool transport |
| PKG-03 | Harness Supply & Verified Launch | Getting a harness onto the machine and launching it: managed installs, versions, `Anchor`, launch wrapper, process groups, platform seams | Shared folder, release checks, launch, process lifecycle | What happens after launch |
| PKG-04 | Harness Adapters & Test Fidelity | Speaking each supplier's wire as an equal adapter, and proving it against the real runtime | Codex, Claude Code and Antigravity adapters; tested versions; conformance suite; per-harness access ceiling and subagents | Contained mode (PKG-06); tool transport (PKG-05) |
| PKG-05 | MCP Tool Plane | Carrying tools to every harness over stateless Streamable HTTP MCP | The bridge, namespaces, Codex on MCP, external servers, bearer handling | Tool semantics, which belong to the application |
| PKG-06 | Contained Sessions | Running a strict session for a contained host on any harness | The contained contract, contained mode per adapter, retirement of the Codex-only engine | The host's own sandbox, relay and admission |
| PKG-07 | Desktop Kit | The optional Tauri adapter and interface package | IPC commands, interface parts, `StandardLayout` | Any application's own layout or domain |

## 8. Deliverables

`Deliverables.csv` holds every field. The phase hints give the stated order.
§13 gives the treatments.

| DeliverableID | Name | Type | Envelope | PhaseHint |
|---|---|---|---|---|
| DEL-01-01 | Native Module/Dependency Boundary Check & Mechanical PR Diff Router | CI_CD_CHANGE | M | 0 (completed) |
| DEL-01-02 | Fast Purpose-Bound PR Gate, Coverage/Mutation & Failing-Main Disarm | CI_CD_CHANGE | M | 0 (completed) |
| DEL-01-03 | Adversarial Gate-Attack Regression Suite | TEST_SUITE | M | 0 (completed) |
| DEL-01-04 | Native Boundary and Module-Size Checks | CI_CD_CHANGE | M | 6 |
| DEL-02-01 | Harness-Agnostic Core and Harness Ports | EXTENSION_POINT | L | 2 (coupled core) |
| DEL-02-02 | Unified Routing Index | DATA_MODEL_CHANGE | M | 2 |
| DEL-02-03 | Capability Flags and Queued Send | BACKEND_FEATURE_SLICE | M | 2 |
| DEL-02-04 | Cross-Harness Assignment in the Core | CAPABILITY_SLICE | L | 4 |
| DEL-03-01 | Minimum and Tested Versions | BACKEND_FEATURE_SLICE | S | 2 |
| DEL-03-02 | Managed Installs Module | BACKEND_FEATURE_SLICE | M | 2 |
| DEL-03-03 | Anchor Crate, Host Launch Wrapper and Process Groups | SECURITY_CONTROL | M | 5 |
| DEL-04-01 | Codex Tested Version 0.174.0 | TEST_SUITE | M | 1 |
| DEL-04-02 | Shared Adapter Conformance Suite | TEST_SUITE | M | 1 |
| DEL-04-03 | Codex Adapter on the Harness Ports | BACKEND_FEATURE_SLICE | L | 2 (coupled core) |
| DEL-04-04 | Access Ceiling and Subagent Callers per Adapter | SECURITY_CONTROL | M | 4 |
| DEL-04-05 | Subagent Visibility on Claude Code and Antigravity | BACKEND_FEATURE_SLICE | M | 4 |
| DEL-05-01 | Tool Plane Module and 0..N Namespaces | BACKEND_FEATURE_SLICE | M | 3 |
| DEL-05-02 | Codex on the Tool Plane | CAPABILITY_SLICE | M | 3 |
| DEL-05-03 | External MCP Servers | CAPABILITY_SLICE | M | 3 |
| DEL-06-01 | Contained Mode Contract and Codex Contained Mode | CAPABILITY_SLICE | L | 5 |
| DEL-06-02 | Contained Mode on Claude Code and Antigravity | CAPABILITY_SLICE | M | 5 |
| DEL-07-01 | One Declaration of IPC Operations | API_CONTRACT | M | 6 |
| DEL-07-02 | Harness Lifecycle in the Interface | UX_UI_SLICE | M | 6 |
| DEL-07-03 | Conversation Parts by Capability | UX_UI_SLICE | M | 6 |

**Stated order.**

1. `DEL-04-01`, `DEL-04-02`.
2. Coupled core {`DEL-02-01`, `DEL-04-03`}, then `DEL-02-02`, `DEL-03-02`,
   `DEL-03-01` and `DEL-02-03`.
3. `DEL-05-01`, `DEL-05-02`, `DEL-05-03`.
4. `DEL-04-04`, `DEL-02-04`, `DEL-04-05`.
5. `DEL-03-03`, `DEL-06-01`, `DEL-06-02`.
6. `DEL-07-01`, `DEL-07-02`, `DEL-07-03`, `DEL-01-04`.

**What is removed.**

| Deliverable | Removes |
|---|---|
| `DEL-04-03` | Codex code from the core |
| `DEL-02-02` | `harness-threads.json` and the Codex-only thread routing |
| `DEL-03-02` | Install code from the engine crate |
| `DEL-05-02` | Codex `dynamicTools` for standard-session application tools |
| `DEL-02-04` | `MOD-03`, `IF-05`, the `lib.rs` departure, and `dynamicTools` for the `chirality` namespace |
| `DEL-06-01` | `crates/embedded`'s Codex engine and `IF-02`, the last use of `dynamicTools` |
| `DEL-07-01` | Three hand-kept command lists |
| `DEL-01-04` | The JavaScript module parsers and the core-layering scan |

## 9. Scope Ledger

`ScopeLedger.csv` is authoritative. It holds all 67 Scope Items:
`SOW-001`–`SOW-008` of the completed `PKG-01`, and `SOW-009`–`SOW-067`.

- Every item has exactly one `PackageID`.
- Every `IN` item maps to at least one Deliverable.
- `OUT` and `TBD` items map to none.

## 10. Coverage & Telemetry

Revision: Group 2 draft, revision 2 (after the order and depth examination of `bb4b8bd`), 2026-12-04, on accepted Group 1 commit `edc0abc`.

| Metric | Value |
|---|---|
| ScopeItemCount | 67 (IN 49, OUT 14, TBD 4) |
| PackageCount | 7 |
| DeliverableCount | 24 (21 new; 3 completed in `PKG-01`) |
| ObjectiveCount | 10 (`OBJ-001`–`OBJ-010`) |
| UnassignedScopeItems | 0 |
| ScopeItemsWithoutDeliverableMapping (IN) | 0 |
| UnmappedObjectives | none |
| ContextEnvelopeCounts | S 1, M 19, L 4, XL 0 |
| ModuleCount / InterfaceCount | 9 (`MOD-01`–`MOD-09`, one retiring) / 16 (`IF-01`–`IF-16`, two retiring) |
| ModulesWithoutSteward | none |
| InterfacesWithoutOneDefiner | none |
| ContendedModulesWithoutTreatment | none |
| Register validator | `validate_decomposition_registers.py execution --families XRG`: 0 errors, 0 warnings |

**Contended Modules.**

| Module | Deliverables that land in it | Deliverables | Packages | Treatment |
|---|---|---|---|---|
| `MOD-02` | DEL-02-01, DEL-04-03, DEL-02-02, DEL-03-01, DEL-02-03, DEL-05-01, DEL-05-03, DEL-02-04, DEL-07-01 | 9 | 5 | Order |
| `MOD-03` | DEL-04-03, DEL-02-04 | 2 | 2 | Order, with an assignment replay parity check |
| `MOD-07` | DEL-05-01, DEL-05-02, DEL-06-01 | 3 | 2 | Order |
| `MOD-09` | DEL-02-01, DEL-04-03, DEL-02-02, DEL-02-03, DEL-02-04, DEL-03-02, DEL-03-03, DEL-04-01, DEL-04-04, DEL-04-05, DEL-05-01, DEL-05-02, DEL-05-03, DEL-06-01, DEL-06-02 | 15 | 5 | Order, with its cost stated (`G2-03`) |
| `MOD-08` | DEL-04-01, DEL-03-02, DEL-03-01 | 3 | 2 | Order |
| `MOD-01` | DEL-03-03, DEL-06-01 | 2 | 2 | Order |
| `MOD-05` | DEL-04-02, DEL-05-02, DEL-02-04, DEL-04-05, DEL-07-01, DEL-07-02, DEL-07-03 | 7 | 4 | Order; replay data regenerated and compared, never merged by hand |

**Open issues by type.**

| Type | Count | Issues |
|---|---|---|
| Owner decision | 4 | G2-01, G2-02, G2-06, G2-08 |
| Sizing exception | 1 | G2-04 (four `L` Deliverables) |
| Contention cost | 1 | G2-03 |
| Unverified assumption | 3 | G2-05, G2-10, G2-11 |
| Naming at setup | 1 | G2-07 |
| `TBD` scope awaiting another party | 1 | G2-09 (SOW-063–SOW-065) |

## 11. Product Structure

**Form.** The full form is used, because the present structure is
provisional (`execution/PRODUCT_STRUCTURE.md`, "pending owner
ratification") and `v0.5.0` reshapes it. Work runs in more than one lane, so
the treatments are given.

**Rules for the division.**

- **Crates hold the boundaries.** Each Rust Module is one crate, so that
  Cargo's dependency graph holds the order (SOW-048). The core cannot name a
  harness because it does not depend on the adapters.
- **One crate for all three adapters.** They are private submodules of one
  crate. No separate consumer needs one adapter alone, and Rust privacy keeps
  them apart.
- **Dependencies point inward.** The core defines ports and depends on
  nothing. Transport, storage and adapters depend on it (`D-07`).

### Modules, in dependency order

| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Locations | Notes |
|---|---|---|---|---|---|---|---|---|---|---|
| MOD-06 | Harness runtimes | Runs the agent: Codex app-server, Claude Code and Antigravity, owned by other projects | Their insides; the product sees their wire and command line at each Tested Version | PKG-04 | - | Separate processes | external | yes | - | `PKG-04` answers for Tested Versions and changing them. The Minimum Versions are kept in `MOD-08` |
| MOD-01 | Verified Launch | Verifies an executable by digest and launches exactly the file it hashed, optionally inside a host launch wrapper and always in its own process group, and supervises the child as the one owner of group cleanup and reaping | Per-platform anchoring (descriptor, inode, Windows handle and Job Object), wrapper composition, process-group start, kill and reaping | PKG-03 | - | Rust library | exists | yes | `crates/anchor` (from `crates/embedded`) | Keeps its ID. `DEL-03-03` moves `Anchor` into its own crate. `DEL-06-01` removes the Codex contained engine that shared `crates/embedded` |
| MOD-02 | Engine Core | Owns projects, threads, turns, the numbered events and snapshot, workflows, the person's part, capabilities, the routing index and assignment, through one typed API, and reaches harnesses only through its ports | Session and turn state, event numbering, routing and assignment delivery, the shape of the API and its generated bindings, the operation declaration | PKG-02 | - | Rust library (host process) | exists | yes | `crates/core` (new crate `chirality-engine-core`) | Keeps its ID. Its Codex parts leave for `MOD-09`, and `MOD-03` merges into it. The routing index's layout stays private to it and is read only through it; it is not a published format |
| MOD-03 | Thread Assignment | Codex-only thread assignment | Delivery, cursors, access ceiling on Codex | PKG-02 | MOD-02 | Rust submodule | retiring | yes | `crates/engine/src/assignment` | `DEL-02-04` removes it into `MOD-02` |
| MOD-07 | MCP Tool Plane | Serves tool namespaces to a supplier process over loopback stateless Streamable HTTP MCP, admitting calls only under a `TurnLease` | MCP protocol handling, the bearer, admission, bounds, request-ID reuse | PKG-05 | MOD-02 | Rust library (loopback listener) | proposed | yes | `crates/mcp` | Carved from `crates/engine/src/mcp` |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder, with Minimum and Tested Versions | The shared folder, release channels, checksum and version probe, staging and promotion, leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library | proposed | yes | `crates/install` | Carved from `crates/engine/src/harness` (install, folder, promote, stage, manage, http, extract) |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports, in standard and contained mode, and puts the engine together | Each supplier's wire, history loading, subagent projection, access mapping, contained-mode framing and catalog policy, which adapters exist | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07, MOD-08 | Rust library (host process) | proposed | yes | `crates/engine` (crate `chirality-engine`, the one applications depend on) | Carved from the present `MOD-02`. Its public crate re-exports `MOD-02`'s API |
| MOD-04 | Tauri IPC Adapter | Carries each engine operation over Tauri IPC and forwards events with marks | Command registry, ACL, event forwarding, app lifecycle | PKG-07 | MOD-02, MOD-09 | Rust / Tauri desktop host | exists | yes | `crates/tauri` | — |
| MOD-05 | Interface Package | Engine client, generated types, state, the interface parts and `StandardLayout` | Host transport, state reduction, layout and styles | PKG-07 | MOD-02, MOD-04 | TypeScript / React webview | exists | no | `packages/ui` | Unchanged root and exclusions |

**Recorded departures.**

- **In the target:** none.
- **Until `DEL-02-04`:** `MOD-02 -> MOD-03` in `crates/engine/src/lib.rs`
  stays recorded.
- **While the core is carved out:** the carving Deliverables keep
  `execution/PRODUCT_STRUCTURE.md`'s Locations true (§13, shared things).

**Second implementations kept on purpose, until their end condition.**

| Kept implementation | Parity check | End condition |
|---|---|---|
| Codex `chirality` namespace on `dynamicTools` (`MOD-03`, `IF-05`) beside application tools on MCP (after `DEL-05-02`) | `testkit::replay::assignment_access` and the other recorded assignment tests pass unchanged at every Deliverable | `DEL-02-04` serves `chirality` over the tool plane and replaces them with cross-harness recordings |
| Codex contained engine (`crates/embedded`, `IF-02`) beside contained mode on the unified stack | `crates/embedded/tests` (`embedded_recorded`, `embedded_memory`, `limits_props`) pass unchanged | `DEL-06-01` ports the memory checks, they pass on the shared stack, then it deletes the crate |

## 12. Interface Register

Grouped by provider. No consuming Deliverable is named.

| InterfaceID | ProviderModuleID | Kind | Offers | MustHold | DefinedBy | ChangeRule | Standing | Notes |
|---|---|---|---|---|---|---|---|---|
| IF-09 | MOD-06 | process | Codex app-server JSON-RPC over stdio | The engine speaks only what the Tested Version offers; recorded transcripts agree with it | `external:codex-0.174.0` | in step | exists | Moved from `0.171.0` by `DEL-04-01`. The Minimum Version is in `MOD-08` |
| IF-11 | MOD-06 | process | Antigravity `agy acp` over stdio | As IF-09 | `external:agy-1.5.22` | in step | exists | Tested Version observed in S2 |
| IF-12 | MOD-06 | process | Claude Code stream-JSON over stdio | As IF-09 | `external:claude-code-2.1.337` | in step | exists | Tested Version observed in S2 |
| IF-15 | MOD-06 | stored format | Claude Code's project-keyed JSONL session history under the supplier's profile | The engine reads it and never writes it. The layout read is the one at the Tested Version | `external:claude-code-2.1.337` | in step | exists | Read by the Claude Code adapter (`harness/claude/history.rs` today) |
| IF-16 | MOD-06 | network | Each supplier's official release channel: release manifest, download, published digest, and the installed binary's `--version` output | A release is accepted only when its digest matches the channel's and its version probe answers the expected version | `docs/harnesses.md` §Release channels | in step | exists | Read by `MOD-08` (`harness/channel.rs`, `install.rs` today) |
| IF-01 | MOD-01 | cross-repository | `probe` and `Anchor` for a managed launch (a leased executable whose digest the shared folder records) and a `path_override` launch (unleased); an optional host launch wrapper (such as a `sandbox-exec` prefix, a cleared environment, a process group); a supervised child | Nothing runs before its digest is checked. The file hashed is the file run, also inside a wrapper. Where a platform cannot establish this, the launch fails with a typed error. One supervisor ends the process group before it reaps the child, on requested Stop and on spontaneous death. No other part waits on the child | DEL-03-03 | versioned | exists | The wrapper and supervision are added to the existing contract rather than given a new row |
| IF-02 | MOD-01 | cross-repository | `EmbeddedEngine` and its types | As today until removed | `docs/embedding.md` | versioned | retiring | `DEL-06-01` removes it. `IF-14` replaces it |
| IF-03 | MOD-02 | cross-repository | Public Rust API and its generated TypeScript bindings, including the operation declaration, capability flags, tool namespaces and the external-server auth callback | Typed at every boundary with no hand-built JSON. Bindings equal a fresh `npm run bindings`. The API names no harness-specific behaviour beyond what a capability flag declares | DEL-02-01 | versioned | exists | Re-exported by `chirality-engine` (`MOD-09`) |
| IF-05 | MOD-02 | extension point | `EngineHooks` | As today until removed | `crates/engine/src/hooks.rs` | free | retiring | `DEL-02-04` removes it with `MOD-03` |
| IF-06 | MOD-02 | process | `chirality` namespace: `assign`, `message`, `threads`, `read`, `close`, on every harness | An assigned thread never starts above its assigner's access and rises only through the harness's own request. A nested `assign` from an identified subagent is refused. No transcript is stored | DEL-02-04 | free | exists | Provider moves from `MOD-03`. `docs/assignment.md` is rewritten |
| IF-13 | MOD-02 | extension point | Harness ports: `HarnessAdapter` (open, prompt, steer, interrupt, fork, close, history, supplier requests and their answers, capability flags, access ceiling, subagent caller, standard or contained mode) and `HarnessInstalls` (state, install, update, cancel, roll back, apply, a leased managed executable or an unleased `path_override` one) | The core reaches a harness only through these ports. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. A managed executable is handed out only verified and leased | DEL-02-01 | free | proposed | A new adapter adds its own files behind the port, but also edits shared places: the `Harness` enum in IF-03, configuration and `Harness::ALL`. Those are changes, shown by the coupled core's synthetic adapter (`G2-03`) |
| IF-10 | MOD-07 | process | `mcp::Bridge`: loopback stateless MCP per supplier process or session, `0..N` namespaces, per-caller `begin` (`TurnLease`), `deactivate`, `close`, `start_raw` | Loopback only. The bearer is private, compared in constant time, and kept out of formatting, logs and persistence. Discovery is allowed before the first prompt. The endpoint lives as long as its supplier process or session. Each call is admitted only under an active lease of its caller's own turn (a subagent's own turn included), with typed caller, project and turn, and is refused after that turn's Stop. In a contained session, a refusal is reported to the session's `TerminationCause` owner, and encoding buffers are bounded. Raw arguments are kept as sent, duplicate keys included. A reused request ID is refused. `close` returns once every handler has been dropped | DEL-05-01 | versioned | exists | Provider moves from `MOD-02` |
| IF-04 | MOD-08 | stored format | Managed-harness shared folder | `active.json` changes only by atomic rename under `.lock`. A leased version is never pruned. Promoted releases are read-only and, for Codex, match `.verified.json` before launch | `docs/harnesses.md` §The shared folder | frozen | exists | Provider moves from `MOD-02`. Version records stay outside the frozen layout, or are versioned first |
| IF-14 | MOD-09 | cross-repository | Contained session on any harness over the host's launch and transport: limits, catalog policy, typed refusals and item classes, `TerminationCause` | Memory is reserved at start and never grown; transport channels and MCP encoding buffers are bounded and counted in it. Anything outside the catalog ends the session, and a refusal by the bridge reaches the one cause owner. Each supplier's unavoidable built-in stubs are listed in the contract. There is one terminal cause with fixed precedence, readable after close. There are no external MCP servers | DEL-06-01 | versioned | proposed | Replaces `IF-02` |
| IF-07 | MOD-04 | cross-repository | One `engine:<method>` command per IPC-callable operation, the event channel with marks, the `allow-engine` permission set | Commands, `COMMANDS`, the permission set and the interface client are generated from the one operation declaration in `IF-03`, and nothing is kept by hand | DEL-07-01 | versioned | exists | — |
| IF-08 | MOD-05 | cross-repository | `@chirality/engine-ui` exports | Packs and builds in a clean consumer. The parts use nothing the engine does not expose. No tests are packed | `packages/ui/package.json` | versioned | exists | — |

## 13. Allocation

A landing is recorded against the Module in the target. Until the carving
Deliverables land, the code of `MOD-07`, `MOD-08` and `MOD-09` sits in
`crates/engine`.

| DeliverableID | Lands in |
|---|---|
| DEL-01-01, DEL-01-02, DEL-01-03 | none (completed) |
| DEL-01-04 | none |
| DEL-02-01 | MOD-02 changes (moves to its own crate; defines IF-13; changes IF-03); MOD-09 changes (Claude Code and Antigravity onto IF-13) |
| DEL-04-03 | MOD-09 adds (Codex adapter); MOD-02 removes (Codex session); MOD-03 changes (follows the Codex internals it uses; replays unchanged) |
| DEL-02-02 | MOD-02 changes (routing index); MOD-09 removes (`harness-threads.json` index) |
| DEL-02-03 | MOD-02 changes (IF-03, IF-13, queue); MOD-09 changes (each adapter's declaration) |
| DEL-02-04 | MOD-02 changes (assignment; IF-06); MOD-03 removes; MOD-02 removes (IF-05); MOD-09 changes (Codex marks; `chirality` off `dynamicTools`); MOD-05 changes (assignment replay data) |
| DEL-03-01 | MOD-08 changes; MOD-02 changes (IF-03 version fields) |
| DEL-03-02 | MOD-08 adds; MOD-09 removes (install code) |
| DEL-03-03 | MOD-01 changes (own crate; IF-01; supervisor); MOD-09 changes (launch through the wrapper; child lifecycle handed to the supervisor) |
| DEL-04-01 | MOD-06 changes (IF-09 Tested Version); MOD-09 changes (protocol types); MOD-08 changes (Codex minimum) |
| DEL-04-02 | MOD-05 changes (shipped replay data in `src/testing/engine-data`) |
| DEL-04-04 | MOD-09 changes |
| DEL-04-05 | MOD-09 changes; MOD-05 changes (subagent replay data) |
| DEL-05-01 | MOD-07 adds (defines the IF-10 changes); MOD-02 changes (IF-03 namespaces, project on calls); MOD-09 changes (bridge per session) |
| DEL-05-02 | MOD-09 changes (Codex MCP; removes application `dynamicTools`); MOD-07 changes (caller from `_meta`); MOD-05 changes (tool-call replay data) |
| DEL-05-03 | MOD-02 changes (IF-03 callback); MOD-09 changes (wiring per adapter) |
| DEL-06-01 | MOD-09 changes (defines IF-14; Codex contained mode); MOD-07 changes (refusal reporting; bounded encoding); MOD-01 removes (Codex contained engine, IF-02) |
| DEL-06-02 | MOD-09 changes |
| DEL-07-01 | MOD-02 changes (operation declaration); MOD-04 changes (IF-07); MOD-05 changes (generated client) |
| DEL-07-02 | MOD-05 changes |
| DEL-07-03 | MOD-05 changes |

**Treatments of contended Modules.**

- **`MOD-02` — order.** The coupled core comes first, then `DEL-02-02`,
  `DEL-03-01`, `DEL-02-03`, `DEL-05-01`, `DEL-05-03`, `DEL-02-04` and
  `DEL-07-01`. This is the same order as §8 and the phase hints. A change from outside `PKG-02` (`DEL-04-03`, `DEL-03-01`,
  `DEL-05-01`, `DEL-05-03`, `DEL-07-01`) is examined in its review against
  the `MustHold` of IF-03 and IF-13.
- **`MOD-09` — order, one Deliverable at a time.** `DEL-04-01`, then the
  coupled core, `DEL-02-02`, `DEL-03-02`, `DEL-02-03`, `DEL-05-01`,
  `DEL-05-02`, `DEL-05-03`, `DEL-04-04`, `DEL-02-04`, `DEL-04-05`,
  `DEL-03-03`, `DEL-06-01` and `DEL-06-02`. The cost is that `MOD-09` sets
  the pace of phases 2–5 (`G2-03`). IF-13 is an extension point only for a
  new adapter. These Deliverables change existing adapters.
- **`MOD-08` — order.** `DEL-04-01`, then `DEL-03-02`, then `DEL-03-01`. Each
  is examined against IF-04.
- **`MOD-01` — order.** `DEL-03-03`, then `DEL-06-01`. The removal in
  `DEL-06-01` is examined against IF-01.
- **`MOD-03` — order.** `DEL-04-03`, then `DEL-02-04`. Until `DEL-02-04`, the
  assignment replays pass unchanged (§11, second implementations). The
  change in `DEL-04-03` is examined against IF-06.
- **`MOD-07` — order.** `DEL-05-01`, then `DEL-05-02`, then `DEL-06-01`. The
  change in `DEL-06-01` is examined against IF-10.
- **`MOD-05` — order.** `DEL-04-02`, `DEL-05-02`, `DEL-02-04`, `DEL-04-05`,
  `DEL-07-01`, `DEL-07-02`, `DEL-07-03`. Replay data in
  `src/testing/engine-data` is written by the engine's export and never
  merged by hand. The `interface_data` comparison catches stale data.

**Shared things outside the product structure.**

| Shared thing | Kind | Deliverables | Treatment |
|---|---|---|---|
| Workspace `Cargo.toml` members | authored | DEL-02-01, DEL-03-02, DEL-03-03, DEL-05-01, DEL-06-01 | The stated order. One member line each |
| `Cargo.lock`, `packages/ui/package-lock.json` | generated | any | Regenerated by Cargo and npm, never merged by hand |
| `packages/ui/src/engine/bindings`, `types.ts`, and `commands.ts` after DEL-07-01 | generated | any that changes IF-03 | Regenerated by `npm run bindings`. The zero-drift check holds them |
| Recorded Codex transcripts and fixtures | reference data | DEL-04-01 captures; DEL-05-02 and DEL-06-01 recapture | Recapturing is a reference-data change named in that Deliverable. The coupled core must replay them unchanged |
| Conformance scenarios | authored | DEL-04-02 creates; later Deliverables add | One file per scenario. The runner reads the folder, so adding a scenario edits no shared file |
| `.github/scripts/*`, `.github/workflows/*` (including `thin-path.mjs` stage names) | authored | Module-carving Deliverables, DEL-01-04 | Each carving Deliverable keeps the present checks passing. `DEL-01-04` replaces the parsers last, and moves `changed-lines.mjs`'s product-line classification (which imports `rust-modules.mjs`) onto native data first |
| `.github/scripts/product-structure.mjs` and the live `PRODUCT_STRUCTURE.md` | authored | setup; carving Deliverables | The parser rejects a `DEL-XX-YY` definer and requires Locations to resolve to tracked files. At setup the live file keeps present Locations and existing-artifact definers. Each carving Deliverable adds its Module's row, Locations and definer path in the change that creates the crate, so CI never sees a Location that does not exist |
| The `bindings` script in `packages/ui/package.json` and its assertion in `checks.yml` | authored | DEL-02-01 | Both are retargeted together when the API types leave `crates/engine` |
| Thin path (`crates/tauri/tests/thin_path.rs`, `thin-path.mjs`) | authored | DEL-05-02 | Today it calls `Engine` directly with `tools: None`. `DEL-05-02` makes it start through Tauri IPC (IF-07) and observe an application tool call |
| `execution/PRODUCT_STRUCTURE.md` | authored | setup; then each Module-changing Deliverable | Setup places this structure. Each Deliverable corrects Locations in its own change (`AGENTS.md`) |
| `docs/PRD.md`, `AGENTS.md`, `docs/harnesses.md`, `docs/assignment.md`, `docs/embedding.md` | authored | the Deliverable whose change they describe | Each Deliverable updates the Standing and wording it changes, in the same change. `DEL-03-01` removes the "pin" wording (`G1-02`) |

## 14. Examination and Integrated Path

Each check below can be run repeatedly while the work is under way. Real-runtime
runs are local and use a stub model. Pull requests replay recorded data
(SOW-008).

| DeliverableID | Expected examination and what it observes | Cheap |
|---|---|---|
| DEL-01-04 | The gate-attack suite runs on the new checks: a crate dependency against the order fails, and a source file over the limit fails. The present tree passes. `changed-lines.mjs` selects the same product lines before and after. The removed parsers are gone | yes |
| DEL-02-01 + DEL-04-03 | Shared check of the coupled core, below | yes |
| DEL-02-02 | After a restart, every thread opens on its harness. The index holds no message text | yes |
| DEL-02-03 | The snapshot shows each adapter's capability flags. A Send during a running turn on a harness without `steer` arrives after the turn ends | yes |
| DEL-02-04 | Recorded cross-harness assignment (assign, message, read, report, close) for each pair of harnesses. End to end, an assigned thread starts at or below its assigner's ceiling. A nested `assign` from a Codex subagent is refused. `MOD-03`, `IF-05` and the last standard-session `dynamicTools` are gone | yes |
| DEL-03-01 | The version tests: a release below the minimum is refused. The tested version is reported for each harness | yes |
| DEL-03-02 | The install tests pass in the new crate. A shared folder written at `v0.4.0` reads and promotes unchanged. A managed launch holds its lease; a `path_override` launch runs unleased | yes |
| DEL-03-03 | The `Anchor` tests pass. A launch through a `sandbox-exec` wrapper runs the hashed file. A supplier's grandchild is gone after a requested Stop and after the supplier dies on its own. Only the supervisor reaps | yes |
| DEL-04-01 | Every recorded Codex test passes on data captured at `0.174.0`, and the protocol types are regenerated | yes |
| DEL-04-02 | The same scenarios pass on each of the three runtimes, and interface tests replay their data. `interface_data` fails when the committed replay data differs from what the current adapters produce from the recorded input | yes |
| DEL-04-04 | At the adapter port, a thread opened with a target harness and an assigner's ceiling starts at or below it on each harness. Tool calls carry the Codex subagent caller | yes |
| DEL-04-05 | Recorded Claude Code task frames become subagent items that can be followed and stopped. An Antigravity subagent shows as one tool call | yes |
| DEL-05-01 | The bridge tests: two concurrent live threads are each admitted under their own lease, a subagent's call is admitted under its own turn after its parent's turn has ended, and each is refused after the relevant Stop. Also checked: `0..N` namespaces, reserved namespaces refused, typed caller, project and turn on every call, raw arguments with duplicate keys kept, reuse refused | yes |
| DEL-05-02 | Codex calls application tools over MCP after start, resume and fork, and from a subagent. No bearer is on disk for any harness. Application tools no longer use `dynamicTools`, and the assignment replays still pass. The thin path starts through Tauri IPC and observes the tool call. Only if the owner sets SOW-067 to IN (`G2-01`): a pre-approved tool needs no prompt | yes |
| DEL-05-03 | A stub external server receives a fresh header per session on each harness. Session configuration offers external servers to standard sessions only | yes |
| DEL-06-01 | The ported memory checks (counting allocator, post-close) pass on the shared stack, including exhaustion and competing causes. On Codex, a contained session given an out-of-catalog tool, or refused by the bridge, ends with the expected cause within its reserved memory. No external server reaches it. Then `crates/embedded` is gone and nothing refers to it | yes |
| DEL-06-02 | The same contained scenario, with no external server, passes on Claude Code and Antigravity | yes |
| DEL-07-01 | The generated lists equal one another. A synthetic second operation added in one place is invoked end to end through the typed `EngineClient` and the ACL in `engine.toml` | yes |
| DEL-07-02 | Interface tests on engine data per harness cover install, Cancel, update, roll back and Apply | yes |
| DEL-07-03 | Interface tests on engine data per capability show actions offered or withheld. The consumer check composes parts outside `StandardLayout` | yes |

**Objectives.**

| ObjectiveID | Check | Carrier |
|---|---|---|
| OBJ-001–OBJ-003 | As accepted for `PKG-01` | PKG-01 |
| OBJ-004 | The conformance suite passes identically on all three adapters, and `MOD-02` has no dependency on `MOD-09` in `cargo metadata` | DEL-04-02; DEL-01-04 |
| OBJ-005 | §5.1 on each harness: interface tests on engine data. The owner's live check at release | DEL-07-02; owner |
| OBJ-006 | §5.2 on each harness: a tool is called during a turn and refused after Stop, with the project set | DEL-05-02 (adds the Codex case to the suite) |
| OBJ-007 | §5.3 on each harness: the contained scenario | DEL-06-02 |
| OBJ-008 | §5.4: recorded cross-harness assignment, plus interface tests for fork, diffs and subagents | DEL-02-04; DEL-07-03 |
| OBJ-009 | §5.5: the conformance suite and interface replay at each Tested Version, with the `interface_data` comparison for every harness | DEL-04-02; then `PKG-02` at each later change |
| OBJ-010 | Bindings zero-drift, the consumer check, and the native boundary and size checks | DEL-01-04 |

**Thin end-to-end path.** An application composes `EngineClient`. A thread
starts on a harness through the Tauri adapter. During the turn the agent
calls one application tool over the tool plane. The numbered events reach the
interface's store.

- **Carrier.** `PKG-02` is the integration owner. `thin-path.mjs` (`PKG-01`)
  runs it.
- **Extension.** The present thin path is Codex-only, calls `Engine` directly
  and gives no tools. `DEL-05-02` makes it start through Tauri IPC (IF-07),
  observe an application tool call, and run on every harness.
- **Replay data.** `PKG-02` carries the `interface_data` comparison that
  `DEL-04-02` extends to every harness: recorded supplier input, through the
  current adapters, to the committed interface replay data. A stale capture
  fails.
- **Stage names.** The stage names follow the Module IDs at setup.

**Coupled core: {`DEL-02-01`, `DEL-04-03`}.**

- **Integration owner.** `PKG-02`.
- **Shared check.**
  - The recorded Codex transcripts and the assignment replays pass unchanged.
  - The conformance suite and the `interface_data` comparison pass on all
    three harnesses.
  - Bindings match a fresh generation.
  - A synthetic test-only adapter registers, then delivers and answers a
    supplier request. Every shared edit it needed is listed (the `Harness`
    enum, configuration, `Harness::ALL`).
- **Why separate checks would not serve.** IF-13 must fit two shapes at once:
  Codex's shared app-server (restart, thread listing, fork, steer) and the
  session-per-thread native harnesses. If the ports were shaped on two
  adapters and Codex then forced onto them, the ports would be reshaped after
  they had been examined.

## 15. Open Issues

**Group 1 issues (resolved; see `D-01`).**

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

**Group 2 issues.**

| ID | Issue | Bears on | Proposed handling |
|---|---|---|---|
| G2-01 | SOW-067 is still `TBD`. G1-08 shows that Codex can approve per tool ahead of time. REQ-018 (the application owns authorization) supports this statement: "An application decides, per tool, whether a call needs the person's approval, and each adapter expresses that through the harness's own approval setting." Whether Antigravity supports per-tool approval is not yet checked | SOW-067, DEL-05-02 | Owner sets SOW-067 to IN with that statement and maps it to `DEL-05-02`, or keeps it `TBD`. `DEL-05-02`'s examination includes per-tool pre-approval only if it is set IN |
| G2-02 | The core depends on nothing, and the adapters and tool plane depend on its ports. The PRD's "adapters under a harness-agnostic core" is read as a runtime layering, not a compile-time dependency | §11, D-07 | Owner confirms |
| G2-03 | `MOD-09` is changed by 15 Deliverables from 5 Packages, so phases 2–5 run one at a time there. Splitting it into one crate per adapter would allow parallel lanes on disjoint adapters, but adds three crates with no separate consumer | MOD-09 | For the order and depth examination. Accept the cost, or split |
| G2-04 | Four Deliverables are `L`: `DEL-02-01` and `DEL-04-03` (coupled core), `DEL-02-04` and `DEL-06-01`. Each is explained in its `ContextEnvelopeNotes`. `DEL-02-04` could split off the removal of `MOD-03` | DEL-02-01, DEL-04-03, DEL-02-04, DEL-06-01 | Accept as exceptions, or split `DEL-02-04` |
| G2-05 | Codex `0.174.0` must still accept `dynamicTools`: for application tools until `DEL-05-02`, for the `chirality` namespace until `DEL-02-04`, and for the contained engine until `DEL-06-01`. This is not yet checked | DEL-04-01, DEL-05-02, DEL-02-04, DEL-06-01 | Check before `DEL-04-01` starts. If it fails, those removals move into `DEL-04-01`'s phase, or the Codex move waits |
| G2-06 | Threads recorded by `v0.4.0` in `harness-threads.json` are not carried into the new routing index. Breaking changes are allowed, and there are no downstream users | DEL-02-02 | Owner confirms no carry-over |
| G2-07 | Crate names: the core becomes `chirality-engine-core` and the adapters keep `chirality-engine`, which applications depend on. The rename of `crates/embedded` to `crates/anchor` follows | §11 | Settle at setup |
| G2-08 | Real-runtime conformance runs stay local and at release. Pull requests replay recorded data (SOW-008) | DEL-04-02 | Owner confirms |
| G2-09 | SOW-063–SOW-065 stay `TBD` under `PKG-06` until `SWBPIPE`'s new PRD chooses its rule | SOW-063–SOW-065 | Carried |
| G2-10 | Bearer persistence is checked per Tested Version, and only Codex `0.174.0` has been checked. Antigravity `1.5.22` can retain registration details in its private session database (`docs/harnesses.md` §Application tools), so SOW-066 may not hold there. Antigravity per-tool approval is not yet probed | SOW-066, G2-01 | Probe both before `DEL-05-02`. If Antigravity keeps the bearer, the owner decides |
| G2-11 | A `thread/resume` of an already-loaded Codex thread keeps its live MCP connection. A fresh per-session header, attribution, and revocation on Stop therefore need the thread unloaded and reopened, or the earlier endpoint kept until close | DEL-05-02, DEL-05-03, IF-10 | `DEL-05-02` settles it, and its examination resumes a loaded thread |

## 16. Decision Log

| ID | Decision | Basis |
|---|---|---|
| D-01 | **Group 1 issues resolved.** G1-01–G1-03: the post-PRD directions govern directly, and PRD wording follows in `v0.5.0` work (`DEL-03-01` and the docs treatment). G1-04: `Anchor` gets its own crate (`DEL-03-03`) and `IF-02` retires (`DEL-06-01`). G1-05: SOW-047 and SOW-048 are IN. G1-06: Tested Versions are those in S2. G1-07: the stubs are documented in IF-14. G1-08: see `D-02` and `G2-01`. G1-09: see `G2-09` | Owner, PR #47 Checkpoint Group 1 |
| D-02 | **SOW-066 set from `TBD` to IN.** The statement is restated as an adapter condition. Codex writes nothing to disk. The ID is unchanged | G1-08; REQ-008 |
| D-03 | **`PKG-01` kept.** It takes SOW-046 and SOW-048 as `DEL-01-04`, because its domain is the gate. Its completed Deliverables are unchanged | Packages are domains, not phases |
| D-04 | **`MOD-01` keeps its ID** as Verified Launch. The Codex contained engine is removed, and `IF-02` retires for `IF-14`. Containment moves into the adapters, as PRD §3 layer 3 places it | S1.2; PRD §3 |
| D-05 | **`MOD-03` merges into `MOD-02`.** This removes the departure, `IF-05` and the core-layering scan. Assignment is a core rule across harnesses | S1.3, S1.4 `OQ-003`; SOW-048 |
| D-06 | **Present `MOD-02` divided by crate:** core (`MOD-02`), tool plane (`MOD-07`), installs (`MOD-08`) and adapters (`MOD-09`). Each hides a different decision or trust boundary. Crates let Cargo hold the order. The adapters are not divided further | product-structure.md §What to propose; SOW-048 |
| D-07 | **Dependencies point inward through ports (IF-13).** The core depends on nothing | product-structure.md dependency rule; `G2-02` |
| D-08 | **Coupled core {`DEL-02-01`, `DEL-04-03`}** rather than a provisional IF-13 | §14 |
| D-09 | **The host launch wrapper is folded into IF-01**, and the external-server auth callback into IF-03. Neither gets a new row | The fewest Interfaces |
| D-10 | **No separate PRD-sync Deliverable.** Each Deliverable updates the documents it changes, which would otherwise be scope with no Scope Item | Contract: no invention |
| D-11 | **Order and depth examination.** A separate reader examined `bb4b8bd`, and all ten findings (five on order, five on depth) are integrated in this revision. No Order or Depth grid is committed | product-structure.md §Examine the proposal |
| D-12 | **`MOD-02` order made consistent.** `DEL-03-01` comes before `DEL-02-03` everywhere | Examination, order 1 |
| D-13 | **`dynamicTools` removed in three steps**, each guarded by a parity check until its end condition (§11) | Examination, order 2 |
| D-14 | **Supplier boundaries registered.** IF-15 (Claude Code history) and IF-16 (release channels) are added under `MOD-06`, and `MOD-08` depends on `MOD-06`. The routing index stays private to `MOD-02` | Examination, depth 10 |
| D-15 | **One launch supervisor.** `MOD-01` owns process-group cleanup and reaping (IF-01) | Examination, depth 8 |

## 17. Companion Inventory

| File | Package role | Description |
|---|---|---|
| `execution/_Decomposition/DECOMPOSITION.md` | working surface | This document |
| `execution/_Decomposition/ScopeLedger.csv` | authoritative companion register | Every Scope Item with its one Package home, Deliverables, Objectives and open-issue flag |
| `execution/_Decomposition/Deliverables.csv` | authoritative companion register | Every Deliverable with type, artifacts, coverage, objectives, envelope and phase hint |
| `execution/_Decomposition/ContextBudgetQA.csv` | authoritative companion register | Envelope, risk and recommended action per Deliverable |

The registers are authoritative for their content. Where this document
summarises them, the CSVs govern. There is no derived publication artifact.

## 18. Group 3

Final audit: [Pending Checkpoint Group 2]
