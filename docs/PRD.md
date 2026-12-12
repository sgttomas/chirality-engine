# Chirality engine: product requirements

Living product intent for the engine and the parts applications build on.
Technical contracts live in code and types, or in the documents
`execution/PRODUCT_STRUCTURE.md` lists as each Interface's `DefinedBy`.
Where this document and the code disagree, either the code is wrong or this
document needs changing: say which.

## 1. Purpose and scope

The Chirality engine gives an application a built-in agent working on
workflows and on the application's own domain tools. It is an embeddable,
framework-free Rust library that runs the agent harness chosen for each
thread (Codex, Claude Code or Antigravity) and exposes projects,
conversations, workflows and the person's part in them through one typed
Rust API. With it come optional parts an application composes as it wants:

- a Tauri adapter (`crates/tauri`, crate `chirality-engine-tauri`);
- an interface package (`packages/ui`, `@chirality/engine-ui`) of parts and a
  `StandardLayout` built from them.

Goals:

1. A person does real work with an agent on a project folder, with the
   experience of a current agent interface, not a governance tool.
2. A workflow is a first-class thing to pick and use in a conversation.
3. The engine is embeddable: no dependency on an application or its
   framework, one typed API, and the parts use nothing the engine does not
   expose.
4. Any supported harness is an equal citizen: what an application or person
   can do does not depend on which harness a thread runs, except where a
   supplier does not offer it.
5. The code is exemplary: small modules, typed boundaries, tests on what each
   harness really sends, and nothing that does not serve a goal above.

In scope: the engine, its harness adapters and managed installs, its MCP
tool plane, the embedded/contained engine, the Tauri adapter and the
interface package. Out of scope: any application's own domain, interface,
authorization or release.

## 2. Consumers

Every consumer is a standalone application in its own repository that pins
one engine revision.

| Archetype | What it is | What it relies on |
| --- | --- | --- |
| General-purpose workflow application (`sgttomas/chirality-app`) | A thin shell composing the engine, the Tauri adapter, `StandardLayout` and a workflow library | The whole standard experience: harnesses, projects, threads, workflows, approvals, diffs |
| Standalone domain applications (for example a project-estimating application) | Separate repositories with their own domain UI and their own domain tools exposed over stateless MCP; the template for new projects | `EngineClient`, store hooks and parts (`ItemView`, approvals and questions, the `Harnesses` manager) composed into its own layout without being forced into `StandardLayout`; its tools reaching every harness |
| Contained / strict hosts (for example `SWBPIPE` and future engineering or regulated hosts) | Applications that own process launch, session admission, OS sandboxing and domain authorization | Digest-verified launch (`Anchor`), strict catalog-only tool enforcement, bounded memory, one deterministic terminal cause; migrating onto the unified multi-harness, managed-install and stateless MCP foundation |

## 3. Architecture: four layers

Direction confirmed by the owner at Checkpoint A (2026-12-04). Details may
still move; the layering is the direction.

1. **Managed harnesses and verified launch.** Codex, Claude Code and
   Antigravity are optional, equal, unmodified official supplier runtimes,
   managed in one user-level shared folder: Install, Ready, Update, Cancel,
   Roll back, and Apply for Codex's pending restart. No bundled harness binaries, no `PATH` lookup, the
   person's own supplier sign-ins and profiles, checksum verification, and
   every launch through the digest-anchored `Anchor`. A Rust-only
   `path_override` serves tests and specialized hosts.
2. **Stateless Streamable HTTP MCP tool plane.** Transport-stateless MCP over
   Streamable HTTP (`POST /mcp`, JSON responses, no SSE, no stdio child
   processes) is the one tool contract for all three harnesses and for `0..N`
   tool namespaces: in-process Rust tools served by `mcp::Bridge`,
   application-supplied stateless HTTP MCP servers, and the engine's own
   `chirality` orchestration tools.
3. **Symmetric harness adapters, standard and contained.** Codex, Claude Code
   and Antigravity are equal adapters under a harness-agnostic core,
   inverting the `v0.4.0` shape in which Codex is the core and the others are
   added beside it. Each supports standard desktop sessions and contained
   sessions (catalog-only tool policy, bounded buffers, a deterministic
   `TerminationCause`).
4. **Harness-agnostic core and optional desktop kit.** One typed Rust API
   (projects, threads, turns, a numbered event stream, live workflow
   discovery and selection, approvals and questions passed straight through,
   cross-harness assignment and orchestration, subagent visibility where a
   supplier exposes it), plus the optional Tauri adapter (`engine:*`
   commands) and `@chirality/engine-ui` parts and `StandardLayout`.

## 4. Requirements

Standing: **Baseline** is built in `v0.4.0`. **Target** is the `v0.5.0+`
direction and is not yet built; a target requirement is not evidence that it
works. Where a requirement is part built, both are stated.

| Ref | Requirement | Standing | Basis | Examined by |
| --- | --- | --- | --- | --- |
| REQ-001 | The engine depends on no application or UI framework and offers one typed Rust API; the interface's TypeScript types are generated from it and nothing crosses between engine and interface as hand-built JSON. | Baseline | Goal 3; `IF-03` | Bindings zero-drift; consumer check |
| REQ-002 | The person chooses a harness when creating a thread and then the models and settings that harness offers; the association outlives a change of default and a restart. Each harness starts independently: an absent executable, sign-in need or start failure affects only that harness. | Baseline | Goal 4 | Engine tests per adapter |
| REQ-003 | Each harness is the person's managed install in the shared folder: Install, Ready, Update, Cancel, Roll back. Running work is not disturbed: a Claude Code or Antigravity process keeps the binary it started with and new sessions use the promoted version; Codex's one app-server shows a pending restart, moves to the new version once nothing runs, and the person can Apply it at once when nothing runs. Nothing is bundled, nothing is looked up on `PATH`, nothing downloads unless the person asks, and a failed or cancelled update leaves the working version. Releases are the supplier's unmodified official ones, checked against the published checksum and a version probe. Each harness has a Minimum Version and a Tested Version, both in the snapshot; a release below the Minimum Version is never installed, updated or rolled back to, and one made active below it is Incompatible and never started. | Baseline | Owner design (2026-12-03); `IF-04` | Install tests; owner's live check at release |
| REQ-004 | Every harness launch goes through the `Anchor`: nothing runs before its digest is checked, the file hashed is the file run, and where a platform cannot establish that the launch fails with a typed error. | Baseline | `IF-01` | Anchor tests |
| REQ-005 | Supplier authentication and profiles belong to the supplier runtime; the engine never enters, reads or stores a credential. | Baseline | Supplier terms; `AGENTS.md` boundaries | Review; adapter tests with scratch profiles |
| REQ-006 | In Rust only, a host may name a harness executable (`path_override`); such a harness is not managed and the standard interface has no such mode. | Baseline | Tests and contained hosts | Engine tests |
| REQ-007 | An application's tools reach every harness through one stateless Streamable HTTP MCP contract (`POST /mcp`, JSON responses, no SSE, no stdio child processes). | Baseline on all three harnesses for standard sessions; for contained sessions, Baseline on Codex and Target on Claude Code and Antigravity | Owner direction, Checkpoint A | Bridge tests; adapter tests at the Tested Versions |
| REQ-008 | The MCP endpoint is loopback only, admits only a bearer private to the one supplier process or session it serves, compared in constant time. The bearer is registered privately with that supplier only, and is kept out of the endpoint's formatting and serialization, logs and engine persistence. Discovery is allowed before the first prompt, a call is admitted only under its calling thread's own active `TurnLease`, and authority is withdrawn on Stop, completion and shutdown. Payloads, concurrency, time and the encoding's memory are bounded, reuse of an admitted tool-call request ID by the same caller and tool server is refused, and a host may read the raw arguments. | Baseline | `IF-10` | Bridge tests |
| REQ-009 | A session can carry `0..N` tool namespaces over the same contract: application namespaces, application-supplied stateless HTTP MCP servers, and the engine's `chirality` namespace. An application cannot take a reserved namespace. | Baseline for `0..N` application namespaces over one endpoint, the reserved-namespace check, application-supplied servers wired directly to standard sessions with a per-session header where the harness declares `external_mcp_auth`, and the engine's `chirality` namespace served over the tool plane to every standard session; contained sessions carry none | Owner direction, Checkpoint A; `OQ-004` | Bridge tests; external-server tests with a stub server at the Tested Versions |
| REQ-010 | A harness-agnostic core owns projects, threads, turns, the event stream, workflows and the person's part; each harness is an adapter beneath it and no harness is privileged in the core. | Baseline: the core is its own crate (`crates/core`), depends on no adapter and reaches Codex, Claude Code and Antigravity only through the harness ports (`IF-13`); the public API names no harness outside `Harness` and capability values, and every harness is reached through the same operations | Owner direction, Checkpoint A | Engine tests run identically per adapter |
| REQ-011 | The interface offers each action according to the selected harness's declared capabilities; the engine never fakes a capability or event a supplier does not offer. | Baseline: each adapter declares its actions and supplier settings, shown in the snapshot; the core refuses an undeclared action, including a message's attachments or thread mentions, before it reaches the supplier; on a harness without mid-turn steer, a message sent while a turn runs waits in memory and starts a turn of its own when that turn ends (`OQ-005`). The conversation parts use the declared actions for Send, Stop, Steer, Queue (Send without Steer during a turn), Fork, Revert, attachments and mentions. They use the engine’s waiting list to show queued messages | Goal 4; v4 lessons | Adapter tests; conformance scenarios per harness; interface tests on engine data |
| REQ-012 | Approvals and questions are the harness's own, passed straight through to the person and answered through the API; nothing is answered on the person's behalf and no permission model is added over the harness's. | Baseline | Non-goals | Adapter tests |
| REQ-013 | Workflows are discovered in the folders the application names each time they are asked for, read for the person with their name, summary and source, and picked into a message so the agent follows them in that conversation. | Baseline | Goal 2 | Engine tests with a Library edition |
| REQ-014 | Every engine event is numbered; the snapshot and each thread read carry the last number they hold, so a gap is detected and repaired by reading again. Conversation history is the supplier's: the engine writes no durable copy of transcripts. Native adapters load supplier history when a thread opens and hold the live conversation in memory; a Codex read takes its event number before requesting history, so the history it returns can overlap later events, and every event after that number is applied over it. | Baseline | Non-goals | Engine and interface tests |
| REQ-015 | One thread can assign work to another, message it, list and read threads, and close the assignment, whichever harnesses the two threads run. An assigned thread never starts above its assigner's access level; a higher level is reached only through the harness's own permission request. | Baseline for eight of nine harness pairs (`docs/assignment.md`, `IF-06`). Assigning to Antigravity requires full access on Codex or an explicitly selected and confirmed Full access turn on Claude Code. Antigravity cannot establish that ceiling for another Antigravity thread. | Owner direction, Checkpoint A | Recorded transcripts for each of the nine harness pairs |
| REQ-016 | Where a supplier exposes subagents, each is shown under the thread that started it, read and followed live, and stoppable. | Baseline on Codex and Claude Code; on Antigravity 1.5.22, `invoke_subagent` is shown as a tool call and what Antigravity emits on the parent session is shown as that session's (no subagent read or Stop declared) | Owner direction, Checkpoint A | Adapter tests on real runtime output |
| REQ-017 | A contained host can run a session on any harness over its own launch and transport with: digest-verified launch, a strict catalog-only policy that ends the session on anything outside the catalog, memory reserved up front and never grown, typed refusals and item classes, and one terminal cause with fixed precedence, readable after close. | Baseline on Codex (`IF-14` contained mode, `crates/adapters/src/contained`); Claude Code's application-catalog tool policy is Baseline; Target on Claude Code and Antigravity (`DEL-06-02`) | Contained-host needs; owner direction | Contained-mode tests (`crates/adapters/tests/contained_*`); contained-host qualification |
| REQ-018 | An application owns its domain tool catalog, authorization and outcomes. Each admitted call reaches its handler with the calling thread and turn and, always, its project, and the application keeps custody of work it admitted if the caller goes away. | Baseline: `ToolCall::project` is always set; a call from a thread in none of the engine's projects is refused | `IF-10`; domain applications | Bridge and engine tests |
| REQ-019 | The Tauri adapter carries one `engine:<method>` command per IPC-callable engine operation (`Engine::subscribe` is served by the event channel instead) and every event with marks. The interface package's parts work inside an application's own layout, and `StandardLayout` composes them; the parts use nothing the engine does not expose. | Baseline | `IF-07`, `IF-08` | Command-set check; consumer check; interface tests |
| REQ-020 | Engine tests run each harness's real supplier runtime at its Tested Version against a local stub model with scratch profiles; interface tests use data the engine produced; steps that need the owner's sign-in are recorded as such. | Baseline for Codex, and for Claude Code and Antigravity through real-CLI scratch-profile tests against loopback models and interface replay of engine data; Target for the target capabilities above and formal Tested Version qualification of every harness | Goal 5 | The tests themselves; release qualification |
| REQ-021 | When the engine stops a supplier process, or the process dies, the processes that supplier started are ended with it where the operating system allows: each supplier starts in a process group of its own, and the group is ended while the supplier is still unreaped. | Baseline (a process that has left its supplier's group, by a session or process group of its own, is not ended) | `IF-01` | Supervisor tests; lifecycle tests per adapter |

## 5. Done means

1. **First use and harness lifecycle.** A person opens an application with no
   harness installed, installs one from inside it (with progress and
   Cancel), signs in through that supplier, adds a project, and starts. Later
   they update and roll back from the harnesses view without disturbing
   running turns; for Codex they apply the pending restart when nothing runs,
   and a person without Codex never needs to. They come back after quitting and find
   every thread where it was.
2. **Standalone domain application.** A domain application in its own
   repository composes `EngineClient`, store hooks and chosen parts in its own
   layout, gives the engine its domain tools, and those tools are discovered
   and called on a thread of each installed harness, with each call admitted
   only during a running turn and refused after Stop.
3. **Contained session.** A contained host launches a harness executable it
   names by digest, runs one strict session against its catalog, and on any activity
   outside the catalog the session ends with one terminal cause the host can
   read after close, within the memory reserved at start. Target: the same on
   each harness.
4. **Cross-harness workflow and assignment.** A person picks a workflow in a
   thread, approves what the agent asks, reviews its changes as diffs, and forks the
   thread at a message to try an alternative (Baseline on Codex; on other
   harnesses per `OQ-005`). The agent assigns part of the work to a thread on another harness, messages
   it, reads where it stands, and receives its report; the person can open,
   talk to and stop either thread. Eight of nine pairs can assign today.
   Antigravity to Antigravity remains a target subject to the same access ceiling.
5. **Test fidelity.** For each harness, engine tests run that supplier's real
   runtime against a stub model, and the interface's tests replay data the
   engine produced from those runs.

## 6. Platform and compatibility

- **Platform.** macOS on Apple silicon is primary while the engine is built
  out. Platform seams (`Anchor`, process lifecycle, paths) stay clean so
  Windows and Linux can follow later without redesign.
- **One revision.** An application pins one engine revision for its crates
  and the interface package, from this repository, with no registry.
- **Breaking changes.** No compatibility shims or deprecated forms are kept
  across engine revisions; each standalone application pins its revision and
  updates when it adopts a newer one.
- **Shared folder.** The managed-harness folder layout (`IF-04`) stays
  compatible across engine revisions, because applications at different
  revisions share it, unless a change is explicitly versioned.

## 7. Non-goals

These made v4 unusable. None of them is built.

- Explanatory text, warnings and disclosures the person did not ask for.
- A records store, ledger, or second store of conversations a harness
  already keeps.
- A permission or trust model of our own on top of a harness's own.
- State words and counters the person has to interpret.
- Requirements, tests or reviews about the wording of the interface.
- Hand-shaped data between engine and interface.
- Files over about 600 lines; one module doing several jobs.
- Stages, staleness tracking, or a declared workflow position in the engine.
  These may come later, in an application that shows it needs them.
- A standalone daemon, CLI or network-service mode of the engine.
- Applications hosted inside another application: every consumer is its own
  standalone repository.

## 8. Design references

Read these before designing a part.

| Reference | Use it for | Where |
| --- | --- | --- |
| T3 Code | The pattern: wrapping a harness, driving Codex's app-server, threads, forks, approvals and questions, diffs, the side panel, background work | `github.com/pingdotgg/t3code` (MIT); `docs/t3code-patterns.md` |
| Chirality 3.0.1 | Design language only: layout, type, colour, spacing, the feel of the navigator and conversation | Chirality repository history, `projects/chirality-app-dev/frontend` at `cf4653526d2aa24976069275878f4fd4bedd0b9c` |
| Chirality App v4 | Mostly what not to do (§7); positively, what was learned about Codex | `sgttomas/chirality-app`, tags `app-v4/reference-main`, `app-v4/reference-interface` |
| Supplier protocols | Codex app-server, Claude Code stream-JSON, Antigravity ACP, at their Tested Versions | `docs/harnesses.md` §Reference versions |

## 9. Open questions

**OQ-001 — Codex on stateless HTTP MCP.**
Found at Codex `0.174.0` (`DEL-05-02`): per-thread Streamable HTTP
`mcp_servers` in the request `config` hold across start, resume in a new
process and fork; subagents inherit them and name their own thread in
`_meta.threadId`; under `approvalPolicy="on-request"` a call not pre-approved
per tool is asked of the person, and under Full access (`"never"`,
`dangerFullAccess`) Codex runs it with no prompt. Found at Codex `0.174.0`
(`DEL-06-01`): a strict catalog-only mode holds. With Codex's features turned
off, the model is offered the catalog's namespace and the three MCP-resource
stubs alone. Each stub invoked, and any call outside the catalog that Codex
puts on the wire, ends the session (`IF-14`). A call to a tool Codex did not
offer is answered by Codex itself and never reaches the wire. Contained Codex
sessions are on MCP with no dynamic tools, and the separate contained Codex
engine (`crates/embedded`, `IF-02`) is retired. Affects: REQ-009, REQ-015,
REQ-017. Status: answered for Codex; contained sessions on Claude Code and
Antigravity are `DEL-06-02`'s; standard-session application tools are on
MCP.

**OQ-002 — Subagent visibility outside Codex.**
Found at Claude Code `2.1.337` and Antigravity `1.5.22` (`DEL-04-05`). Claude
Code's stream-JSON gives each subagent as a task of the turn that started it:
`system/task_*` frames, its own frames marked with `parent_tool_use_id`, and
its permission requests on the parent's session. `stop_task` ends that
subagent alone while the parent's turn goes on. A background subagent outlives
the turn that started it, and Claude Code then starts a turn of its own. Its
conversation is kept beside the session's. Antigravity's ACP gives
`invoke_subagent` as one tool call, and the subagent's own tool calls and
approvals arrive on the parent's session. `session/cancel` ends the parent and
the subagent together, and nothing stops one subagent alone. Basis: the engine
never fakes unsupported events (REQ-011). Affects: REQ-016. Owner: engine
agent verifies against the real runtimes; owner decides. Status: answered
(`DEL-04-05`). On Claude Code each subagent is one item of the turn that
started it, read live and from history, and stoppable. On Antigravity the tool
call, and what it sends on the parent's session, are shown as that session's,
with no subagent read or Stop declared.

**OQ-003 — Cross-harness assignment metadata.**
Unknown: the least routing metadata (harness, native session ID, assigner and
closed relation; never transcripts) that replaces Codex's in-message mark on
every harness, and where it is kept. Basis: the "no second store of
conversations" non-goal. Affects: REQ-015. Owner: owner decides on the engine
agent's proposal. Needed: before cross-harness assignment is designed.
Status: built (`DEL-02-04`): the routing index keeps, beside each thread's
harness and native session, only who assigned it and whether that assignment
is closed; the mark at the head of each brief, message and report names its
sender on every harness and is read back from the supplier's history.

**OQ-004 — Application-supplied MCP servers.**
Unknown: whether wiring an application's own stateless HTTP MCP server
directly to the harness (the application owning its auth) suffices, or an
optional engine proxy under `TurnLease` admission is needed. Basis: the
application owns its tools' authorization (REQ-018) and admission is
turn-scoped (REQ-008). Affects: REQ-009, REQ-018. Owner: owner decides on the engine agent's proposal.
Needed: before REQ-009 is designed. Status: decided (decomposition S1.4,
`D-16`) and built (`DEL-05-03`): the server is wired directly, with no engine
proxy, and the application enforces admission, attribution and revocation
with the per-session header its callback issues; Antigravity, which keeps the
header on disk, is refused an authenticated server. On Codex `0.174.0` a
live connection keeps its header until the thread unloads or Codex restarts
(the owner's decision, `G2-11`).

**OQ-005 — Harness-specific capabilities.**
Unknown: for capabilities some suppliers lack (`fork`, mid-turn steer,
supplier-specific access or reasoning options), whether the engine only
flags the capability or also provides a fallback (for example queued
delivery where mid-turn steer is absent). Basis: harnesses are equal (goal
4) and the engine never fakes a capability (REQ-011). Affects: REQ-011,
REQ-010, §5 scenario 4.
Owner: owner decides. Needed: before `software-decomp` of the target.
Status: decided (decomposition S1.4): adapters declare honest capability
flags, and where a harness does not declare mid-turn steer, a message sent
during a running turn is queued and delivered when the turn ends.
