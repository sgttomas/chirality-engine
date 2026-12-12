# Contained sessions

Part of the engine's design ([PRD.md](PRD.md), REQ-017). `IF-14`, the
contained session contract, is defined in `crates/adapters/src/contained`
(crate `chirality-engine-adapters`); each harness's contained mode lives
beside its standard adapter (`src/codex/contained` and
`src/harness/{claude,antigravity}/contained.rs`).
It replaced the separate Codex contained engine (`crates/embedded`, `IF-02`)
in `DEL-06-01`: one implementation, on the types, frame transport seam, tool
plane (`IF-10`) and adapters every standard session uses, with verified
launch (`IF-01`, below) behind the host's transport.

A contained session bypasses the desktop parts: it makes no `Store`, keeps
no snapshot, numbers no event, serves no `chirality` namespace and wires no
external MCP server. A host that uses only `IF-14` builds without the
managed installs and the desktop assembly (`crates/install`,
`crates/engine`).

## What the host gives, and what stays with it

The host gives:

- its launch of the supplier and the frame transport over it
  (`frames::Frames`: a `FrameSource`, a `FrameSink` and the `Supplier`). The
  host's source hands it each raw frame before the session reads it;
- the work folder (absolute, UTF-8, at most 1,024 bytes);
- one `Catalog`: a `ToolNamespace` and the handler each admitted call reaches
  with its raw arguments (`mcp::RawToolCall`);
- the `ContainedLimits`;
- the project every admitted call runs under (`ProjectId`, 1 to 256 bytes).

What stays the host's: its OS sandbox and any launch wrapper, how it proves
the file it ran beyond what `IF-01` states, its model relay, admitting the
session, what its tools' arguments mean, authorization and outcomes, and its
own wording. The holds the contained host has not decided (`DEL-06-01`
TBD-001 to TBD-004: a whole-frame lexical scan by the engine, a tool endpoint
inside a deny-by-default sandbox, inspecting what the supplier offers its
model, and requiring a sealed `Anchor` launch) are left open: the session
reads frames with the same bounded decoding the separate engine had, and adds
none of them.

## The Codex session

```rust
impl ContainedCodex { // not Clone; dropping it closes
    pub fn new(config: ContainedConfig) -> Result<(ContainedCodex, ContainedEvents), ContainedError>;
    pub const fn max_bytes(limits: &ContainedLimits) -> u64; // the host reserves this before `new`
    pub async fn connect(&self) -> Result<(), ContainedError>;          // starts the tool plane, writes `initialize`
    pub async fn open_thread(&self, options: &ThreadOptions) -> Result<OpenedThread, ContainedError>;
    pub async fn send_text(&self, text: &str) -> Result<TurnId, ContainedError>;
    pub async fn interrupt(&self) -> Result<(), ContainedError>;
    pub fn remote_control(&self) -> Option<RemoteControl>;
    pub fn finished(&self) -> Finished;      // Future: tasks ended, input and tool plane closed, charges released
    pub fn close(&self);                     // idempotent; never lowers the cause
    pub fn close_with_cause(&self, code: u32);
    pub fn terminal_cause(&self) -> Option<TerminationCause>; // `None` while open
}
pub struct ContainedConfig { pub frames: Frames, pub work_dir: PathBuf, pub catalog: Catalog, pub limits: ContainedLimits, pub project: ProjectId }
pub enum ContainedError { Invalid { reason: &'static str }, Supplier { code: i64, message: String }, Closed { cause: TerminationCause } }
```

- `new` checks the limits, that the catalog's namespace is one the tool
  plane serves (not the engine's `chirality`, not MCP's own, not Codex's own
  `codex`) with at most 64 tools, and the work folder; it keeps nothing it
  refuses. It reserves the event ring and the writer.
- `connect` starts the tool plane for the catalog (`Bridge::start_contained`,
  session-bound), then writes `initialize` with `experimentalApi`, which
  `thread/start`'s `environments` needs; `initialized` follows its reply.
- `open_thread` writes `thread/start`: the given model, provider and
  instructions, the work folder, `ephemeral: true`, the policy,
  `environments: []`, and in `config.mcp_servers` the tool plane as the one
  MCP server, its URL and bearer, each catalog tool `approval_mode:
  "approve"` (under `approvalPolicy: "never"` Codex refuses any tool not
  approved). No `dynamicTools`.
- `send_text` needs remote control `Disabled`, the thread open, no turn
  running and nothing in flight; there is no steering and no queue. Its
  turn's lease on the tool plane begins with its reply and ends with the
  turn, so a call is admitted only in the running turn.
- One method of each kind is in flight at a time; a caller that drops its
  future leaves its method in flight until the reply comes and is discarded.
- Frames to Codex are built in one writer and handed, one at a time, to the
  host's sink by a task of the session's; a send that fails ends the session
  (`Transport(OutputClosed)`), and a close ends a send still waiting.
- One consumer reads Codex's frames, each handled before the next under the
  session's locks, never awaiting; it hands its worker back after 32 frames.

## Limits and the bound

```rust
pub struct ContainedLimits {
    pub pending_calls: u32,  // 1..=16 calls running at once
    pub calls_per_turn: u32, // pending_calls..=1,024
    pub calls: u32,          // 1..=65,536 in the session's life
    pub argument_bytes: u32, // 1..=65,536 of a call's raw arguments
    pub response_bytes: u32, // 1,024..=65,536 of a call's encoded response
    pub event_bytes: u32,    // 256 KiB..=16 MiB of unread events' strings
    pub catalog_bytes: u32,  // 1 KiB..=128 KiB of the encoded catalog
    pub connections: u32,    // 1..=32 tool-plane connections at once
}
```

`ContainedLimits::max_bytes` is the most the session holds on every thread,
computable before it starts. Each of the session's own buffers is charged
to its ledger before it is allocated, at its class (the next power of two of
at least 16 bytes); a charge past the session's rows, or a full event ring,
ends the session with the memory-exhaustion cause
(`Protocol(Fault::OverBudget)`). The event ring (`event_bytes / 512` slots of
128 bytes) and the writer are allocated by `new` and never grow; the tool
plane's record of request IDs, its one lease and the lease's map of running
calls are reserved when it starts. The record keeps a text request ID by a
keyed 128-bit digest, so every entry is one size: a repeated ID always
matches, and two texts share a digest only with negligible probability,
which refuses the later call and never admits a repeat. The tool plane's
buffers are priced at their classes too.

| Row | Bound | At the limits below |
| --- | --- | --- |
| The frame in hand | 128 KiB | 128 KiB |
| The pending read of the next frame | 1 KiB | 1 KiB |
| Decoding: nesting stacks and facts | 4 KiB | 4 KiB |
| The event ring | class(`event_bytes` / 512 × 128) | 64 KiB |
| Unread events' strings | `event_bytes` | 256 KiB |
| Replies until collected, one slot per method | 4 × 4 KiB | 16 KiB |
| The writer | 128 KiB | 128 KiB |
| Fixed: control block, tasks, terminal slot, names | 64 KiB | 64 KiB |
| Tool plane encoding | `connections` × (64 KiB + class(`argument_bytes` + 64 KiB) + class(`argument_bytes`) + class(max(`response_bytes`, `catalog_bytes` + 2 KiB))) | 2,048 KiB |
| Tool plane catalog | class(`catalog_bytes`) + 16 KiB | 144 KiB |
| Tool plane endpoint, lease and running calls | 32 KiB | 32 KiB |
| Tool plane record | class(its table for `calls` IDs) | 128 KiB |
| **Sum** | | **3,085,312 bytes** |

(`pending_calls` 16, `calls_per_turn` 1,024, `calls` 1,024, `argument_bytes`
and `response_bytes` 64 KiB, `event_bytes` 256 KiB, `catalog_bytes` 128 KiB,
`connections` 4.) The host's own allocations are its own: the frames it has
not handed over, its source's and sink's futures, and the catalog it built.

## Frames

The host owns line framing, duplicate keys and numeric fidelity. A frame's
text is at most 131,071 bytes (128 KiB with its line ending) and nests at
most 127 deep. A Codex frame is exactly one of a request, a notification
or a response to a request in flight. Anything else is `Protocol(InvalidFrame)`. Decoding
never unescapes through serde_json: keys are matched on their raw text, so
an escaped key matches nothing; identities (ids, thread, turn and item ids,
at most 256 bytes, no control characters) are unescaped into stack buffers;
Codex's constants (`method`, `item.type`, statuses) are taken only without
escapes. This is the separate engine's decoding, unchanged.

## The catalog policy

Anything outside the catalog ends the session at once with a typed cause,
and the frame that ends it is neither published nor answered:

| What Codex sent | Cause |
| --- | --- |
| An item that is another tool's or a built-in's (`ItemActivity::ForeignToolCall`, `BuiltInTool`) | `Boundary(ForeignOrBuiltInTool)` |
| An item of a type Codex `0.174.0` does not have, or malformed `turn.items` | `Boundary(UnrecognizedToolActivity)` |
| Any request to the client: an approval, `item/tool/requestUserInput`, any other | `Boundary(SupplierRequest)` |
| A request the tool plane refused: an unknown method (`resources/*`), an unknown tool, arguments that are no object or over `argument_bytes`, no running turn, a call limit, a request ID used again, a response over `response_bytes` | `Boundary(BridgeRefusal(Refusal))` |
| Remote control other than `disabled` | `Boundary(RemoteControlNotDisabled)` |
| A plan, compaction or other known item that is no tool call | `StrictPolicy(OtherItem)` |
| Another thread; an unmapped notification; `thread/closed`; a status other than `active` or `idle`; `error` not retried; `warning`; `configWarning`; the tool plane's server failing to start or another server | `StrictPolicy(…)`, naming which |

The tool plane tells each refusal of a request bearing the session's bearer
to the session's one cause owner; a call cancelled by its client or by the
end of its turn is no refusal. A refusal after the session has closed raises
nothing.

Item classes at Codex `0.174.0` (`ItemActivity`): `userMessage`,
`agentMessage`, `reasoning` are `Conversation`; an `mcpToolCall` of the
catalog's server and one of its tools is `CatalogToolCall`; an `mcpToolCall`
of server `codex` is `BuiltInTool(McpResource)`; any other `mcpToolCall`, and
any `dynamicToolCall`, is `ForeignToolCall`; `commandExecution`,
`fileChange`, `webSearch`, `imageView`, `imageGeneration`,
`collabAgentToolCall` and `subAgentActivity`, `functionCallOutput` and any
other `…ToolCall` are `BuiltInTool`; `plan`, `contextCompaction`, `sleep`,
`hookPrompt`, `enteredReviewMode`, `exitedReviewMode` are `Other`; anything
else is `UnrecognizedToolCall`. On `turn/started` and `turn/completed` the
highest of `turn.items` is kept: the boundary kinds, then `Other`, then a
catalog call, then conversation.

## Events

```rust
pub enum ContainedEvent { // tagged `kind`
    RemoteControl { status: RemoteControl },
    Notification { method: Method, turn: Option<TurnId>, item: Option<ItemRef>,
                   activity: Option<ItemActivity>, status: Option<String>, json: String },
    Closed { cause: TerminationCause },
}
pub enum Method {
    ThreadStarted, ThreadStatus, TokenUsage, RateLimits, TurnStarted, TurnCompleted,
    ItemStarted, ItemCompleted, AgentMessageDelta, ReasoningSummaryDelta,
    ReasoningSummaryPart, ReasoningDelta, Retrying, McpServerStatus,
}
```

Events are in wire order. `json` holds the notification's parameters on Codex
(`{}` when absent) and the complete stream-JSON notification on Claude Code.
An event is at most 128 bytes beside its strings.
`Closed` comes last; events not read when the session closes go with it.

## The terminal cause

```rust
pub enum TerminationCause {     // highest first
    External(u32),              // the host's own, by its code
    Boundary(BoundaryCause),
    Protocol(Fault),            // these two rank equal; the first stays
    StrictPolicy(PolicyViolation),
    Transport(TransportEnd),    // InputEnded, OutputClosed
    HostClosed,                 // close() or drop
}
```

- One cause is latched, and replaced only by one of higher rank. So the
  host's `close_with_cause` after another cause still wins, and a later
  `close()` never lowers it.
- `terminal_cause()` stays readable after close for as long as the handle
  lives; `Closed` carries the cause at close, and a cause raised after it is
  seen through `terminal_cause()`.
- **The drain.** When the session ends because its transport did, the
  frames the supplier had already sent and the host's source has ready are read
  first, without waiting (those the source had ready when the drain began,
  as `FrameSource::ready_len` tells, or at most 1,024 when it cannot tell;
  each charged and freed before the next, nothing published or written; a
  line too long to be a frame is `Protocol(OverBudget)`, as it is when read
  before). The highest cause among them is latched. The drain stops when
  nothing from the supplier can outrank it.
- **Closing ends the supplier's input**, before `connect` too: the session
  closes the host's sink even while the host still holds it. Closed on a
  thread with no runtime, it leaves that to `finished`, which ends the input
  before it resolves.

## Codex at its Tested Version (0.174.0)

Recorded in `crates/adapters/tests/fixtures/contained` (`contained_live.rs`
records them from the Codex named by `CHIRALITY_TEST_CODEX`, launched through
`Anchor` with `--strict-config app-server`, a scratch home, the configuration
in `configuration.json` and a loopback stub model; `contained_recorded.rs`
replays them):

- **The offer.** With the host's configuration turning Codex's features off,
  the model is offered the catalog's namespace (`mcp__<namespace>`) and
  Codex's three MCP-resource stubs, `list_mcp_resources`,
  `list_mcp_resource_templates` and `read_mcp_resource`, and nothing else; no
  `chirality` tool. Without `[tools.experimental_request_user_input]
  enabled = false`, `request_user_input` is offered too.
- **The resource stubs**, invoked, start an `mcpToolCall` item (server
  `codex` for the two lists, the catalog's server for a read), and Codex
  asks the tool plane, which refuses `resources/*` with −32601. For a list
  the item comes first and ends the session
  (`Boundary(ForeignOrBuiltInTool)`).
- **`read_mcp_resource` races itself.** Codex sends its `item/started` on
  stdout and its `resources/read` to the tool plane over HTTP concurrently,
  and nothing orders the two channels: the recording shows the request
  arriving first. The session latches whichever `Boundary` cause it sees
  first, the item's `ForeignOrBuiltInTool` or the refusal's
  `BridgeRefusal(UnknownMethod)`; the two rank equal, so the other never
  replaces it. They stay distinct causes: a bridge refusal is reported as
  one.
- **A call Codex does not offer never runs.** A call naming another tool,
  `request_user_input` in a turn that does not allow it included, is
  answered to the model by Codex itself (`unsupported call: …`) and puts
  nothing on the app-server wire, so the session cannot see it and stays
  open. `request_user_input`, where Codex allows it, reaches the client as
  `item/tool/requestUserInput` and ends the session.
- **The tool plane** is discovered after `thread/start`
  (`mcpServer/startupStatus/updated` `starting`, then `ready`): Codex's MCP
  client sends `initialize` (`2025-06-18`), `notifications/initialized` and
  `tools/list`, one connection each. A catalog call starts and completes an
  `mcpToolCall` item around its `tools/call`. An interrupt withdraws the
  turn's lease as it is written, as the standard session does at Stop: the
  call still running is cancelled at once, before Codex ends the turn, and
  the session stays open.
- A stream cut short is `error` with `willRetry: true` (`Retrying`).
- `thread/start` without `experimentalApi` is refused (`environments`), as
  the separate engine found at `0.171.0`.

## Claude Code at its Tested Version (2.1.337)

Use `contained::claude::ContainedClaude` with a fresh session UUID. Launch
in the work folder with `ContainedClaude::arguments(id, &catalog)` and
`ENABLE_TOOL_SEARCH=false`. The arguments include `--restricted --tools ""
--strict-mcp-config`, `--no-session-persistence`, and the catalog's
pre-approved tools in `--allowedTools`. Give `ContainedClaude::new(config, id)`
the same UUID and catalog in the shared `contained::ContainedConfig`.

- `connect` registers just the bridge in `initialize` on stdin. Claude Code
  first probes `server/discover` (2026-07-28), then initializes at
  2025-11-25 and probes for an event stream with a bodyless GET. The bridge
  answers these optional negotiations with −32601 and 405 (`Allow: POST`).
  Only `tools/list` registers discovery. The adapter waits for `mcp_status`
  to report the one dynamic server connected with exactly the catalog's
  names. Control replies can echo headers and stay private.
- `send_text` queues one prompt and returns its UUID as the turn ID.
  The lease starts on that command's `started` frame. It ends at `result`,
  when `interrupt` queues Stop, or on close. The session UUID is the
  thread ID. The same limits, events, close, cause and `finished` contract
  apply as on Codex.
- The model received exactly `mcp__contained__observe` and
  `mcp__contained__solve` for the two-tool catalog. Text and reasoning are
  `Conversation`. A catalog `tool_use` and its `tool_result` are
  `CatalogToolCall`. The adapter checks every block before publishing the
  message. An unoffered `mcp__contained__outside` arrived as `tool_use`
  and ended the session with `Boundary(ForeignOrBuiltInTool)`. A
  `control_request` ends it with `Boundary(SupplierRequest)` without an
  answer. A call over the argument limit ended it with
  `Boundary(BridgeRefusal(InvalidArguments))`.

`crates/adapters/tests/contained_claude.rs` replays the sanitized
`fixtures/contained/claude_*.ndjson` frames and bridge exchanges. Run its
ignored test with `CHIRALITY_TEST_CLAUDE` naming the binary to repeat the
scenarios through `Anchor` against the loopback model. Set
`CHIRALITY_RECORD_CONTAINED=1` to replace the recordings.

## Antigravity at its Tested Version (1.5.22)

The host places `ContainedAntigravity::agent_definition(&catalog)` in
`.agents/agents/contained.md` in the work folder and launches the supplier
there with `ContainedAntigravity::ARGUMENTS`. The definition names one
server and sets `tools: []`. The host must ensure the selected definition
is present when Antigravity starts. The adapter sends the bridge registration
in `session/new` over the host's transport and waits for catalog discovery.

- ACP has no turn-start frame. The lease starts when the transport accepts
  the `session/prompt` write. An interrupt while the write is pending
  prevents admission. The matching prompt reply, interrupt or close ends
  the lease. `session/cancel` stops the turn.
- The model was offered `call_mcp_tool`, `list_resources`, `read_resource`
  and `manage_task`. Only the first can invoke a catalog tool. Another
  server or tool, or use of any of the latter three, ends the session with
  `Boundary(ForeignOrBuiltInTool)`.
- In a fresh supplier profile an approval request preceded the catalog
  call. The adapter ended the session with `Boundary(SupplierRequest)`
  without answering. The successful recording used an isolated profile
  with the supplier's `always-proceed` preset already selected. The
  engine never selects this preset.
- The observed database and sidecar files had mode `0o600`. An ordinary
  session retained registration metadata. The restricted named agent did
  not retain the same test label in the observed runs. Hosts must still
  treat the profile as private. The endpoint closes with its session.

The seven recorded scenarios run in `contained_antigravity`. The live
filter `live_antigravity_contained` also checks revocation against a
concurrent session and one opened after close. It tests the issued header
and any copy found in the restricted session’s private database or
write-ahead log. It reports the byte counts and search result before and
after close. A missing database or an inspection failure cannot establish
absence. Only the live check examines the supplier’s scratch files.

## The separate engine's checks, ported

Every scenario of `crates/embedded/tests` at the base commit (`872cf72`, `main`)
maps to a check on the shared stack. The memory checks
(`crates/adapters/tests/contained_memory.rs`, with `memory/`) count every
allocation on every thread with a global allocator, at classes, from zero
for each scenario: its peak stays within `max_bytes`; once the session has
finished, at most its 64 KiB fixed row remains while its handles live, and
nothing once every handle has dropped; after startup nothing reserved
grows, and a call leaves nothing in its turn.

| Base scenario | Ported check |
| --- | --- |
| `embedded_memory.rs` recorded text turns | the recorded text turns; a text turn, then another (no growth after startup) |
| recorded retry | the recorded retry; a stream cut short, retried |
| tools at depth 123 | a catalog at its bytes: the catalog no longer rides in a frame, so its JSON depth is not the frame's; its size is (`catalog_bytes`) |
| validation's peak, refused configurations | refused configurations keep nothing, a catalog over its bytes refused at `connect` included. The separate engine parsed `tools` from JSON; `IF-14` takes typed tools, so no nesting stack is read at `new` |
| close before connect | close before connect |
| depth 127, then 128 | a notification at depth 127 (now `StrictPolicy(Unmapped)`: one policy), then 128 (`InvalidFrame`) |
| escaped keys, identities and constants | the same frames; an escaped request id is `Boundary(SupplierRequest)`, since a contained session takes no request |
| replies uncollected across repeated calls | replies uncollected across repeated interrupts |
| the ring filled, drained and refilled | the same, with no growth after each drain |
| close mid-turn with a caller waiting and events unread | the same |
| close as Codex's input ends | the same |
| close as the host's output closes | the same |
| close as the host's output is full | no frame is copied into a channel the host could fill: the writer hands its one buffer to the host's sink and waits for it; a close ends that wait (`contained_codex.rs`, a send that never completes) |
| close by dropping the engine mid-connect | close by dropping the session mid-connect |
| `memory/calls.rs` recorded call, answered with 65,515 bytes | the recorded call; a call answered with the largest response |
| recorded call, interrupted | the recorded interrupt; a call pending when the turn is interrupted |
| calls pending and answered, at their largest | every call of `pending_calls` held pending together, with the widest arguments, before any is answered with the largest text; then a turn ended with them all pending (no growth after startup); and calls at once, turn after turn |
| a full record of refused requests, then one more | the record full of the longest (256-byte) text request IDs, then one more (`BridgeRefusal(CallLimit)`): requests from Codex are refused by ending the session, so their record is the tool plane's. A record of 65,536 of them at the smallest other limits: measured, its table is reserved at startup within `max_bytes`, and turns of calls with them grow nothing (`contained_memory.rs`); filled to all 65,536 over 64 turns of 1,024 calls, it, the lease and its map of running calls grow nothing, and the next is `CallLimit` (`crates/mcp/src/leases_tests.rs`) |
| `memory/step3.rs` turn items at depth 127 and 128 | the same; items around the turn and as the items now end the session (`OtherItem`, `UnrecognizedToolActivity`) |
| turn items of every shape | the same shapes, each kept or ending the session by its class |
| the drain: deep items, then a frame too deep | the same |
| the drain: a boundary frame behind harmless ones | the same, with the frame after it left unread |
| the drain as Codex's input ends | the same |
| each strict close | each close of the catalog policy; a request is `Boundary(SupplierRequest)`, arguments over the bound `BridgeRefusal(InvalidArguments)` |
| close_with_cause before and after close | the same |
| `limits_props.rs` (both properties) | `contained_limits_props.rs`, over `IF-14`'s eight limits |
| `embedded_recorded.rs` a text-only whole turn, then another | `contained_recorded.rs`, the recorded sessions told in wire order |
| a stream cut short is retried | the same test |
| a call answered whole | the same test; the call's arguments are the tool plane's (`mcp::RawToolCall`), not an event |
| a call pending when the turn is interrupted | the same test: Codex ends the turn, the call is cancelled with its lease |

## Verified launch (`IF-01`)

**Shared probe, launch anchor and supervisor.** A crate of its own,
`crates/anchor` (`chirality-engine-anchor`), which the adapters, the managed
installs and the desktop assembly depend on, so contained hosts and the managed harnesses
(`docs/harnesses.md`) use the same code. Nothing in it is specific to a
harness. Its modules: `probe.rs` (the anchor and the version probe), with
`probe_unix.rs` and `probe_windows.rs` (anchoring on each platform);
`supervisor.rs` (the supervised child and its supervisor), with
`group_unix.rs` and `group_windows.rs` (process groups on each platform); and
`double.rs` (the test double).

```rust
pub struct Anchor { /* the open file, shared (`Arc<File>`); its (dev, ino, size, mode, mtime, ctime); its SHA-256; on Windows, its final path */ }
pub struct Probe {
    pub path: PathBuf,
    pub sha256: [u8; 32],
    pub version: String, // the version output, cut to 256 bytes
    pub anchor: Anchor,
}
pub struct SpawnSpec<'a> {
    pub args: &'a [&'a OsStr],
    pub env: &'a [(&'a OsStr, Option<&'a OsStr>)], // `None` removes the variable
    pub env_clear: bool,
    pub current_dir: Option<&'a Path>,
    pub stdin: Pipe, pub stdout: Pipe, pub stderr: Pipe,
    pub lease: Option<&'a File>, // held by the child alone (the managed `.in-use` lease, `docs/harnesses.md`)
    pub wrapper: Option<Wrapper<'a>>, // a host launch wrapper, run in place of the supplier
}
pub struct Wrapper<'a> { pub program: &'a Path, pub args: &'a [&'a OsStr] }
pub enum Pipe { Piped, Null, Inherit }
impl Anchor {
    pub fn open(path: &Path, expected_sha256: Option<&[u8; 32]>) -> Result<Anchor, AnchorError>;
    pub fn sha256(&self) -> [u8; 32];
    /// The path the held file resolves to now, for a wrapper's sandbox profile.
    pub fn canonical_path(&self) -> Result<PathBuf, AnchorError>;
    pub async fn version(&self, args: &[&OsStr]) -> Result<String, AnchorError>;
    /// `version`, the child holding `lease` (as `SpawnSpec::lease`); stopped when `stop` completes.
    pub async fn version_with(&self, args: &[&OsStr], lease: Option<&File>, stop: impl Future<Output = ()>) -> Result<String, AnchorError>;
    pub fn spawn(&self, spec: &SpawnSpec) -> Result<SupervisedChild, AnchorError>;
}
/// Only `Anchor::spawn` makes one; it cannot be built, waited on, killed or reaped by a caller.
pub struct SupervisedChild {
    pub stdin: Option<tokio::process::ChildStdin>,
    pub stdout: Option<tokio::process::ChildStdout>,
    pub stderr: Option<tokio::process::ChildStderr>,
    /* its supervisor's handle */
}
impl SupervisedChild { pub fn stop_handle(&self) -> Stop; }
impl Stop { // Clone
    pub fn stop(&self);                                 // ends the supplier's whole process group, now
    pub fn exited(&self) -> impl Future<Output = Exit>; // once the group has been ended and the supplier reaped
    pub fn exit(&self) -> Option<Exit>;
}
pub struct Exit { pub code: Option<i32> } // on Unix `None` when a signal ended it, a Stop's included
/// `Anchor::open`, then `Anchor::version`.
pub async fn probe(path: &Path, expected_sha256: Option<&[u8; 32]>, version_args: &[&OsStr]) -> Result<Probe, AnchorError>;
pub enum AnchorError {
    NotRegularFile, Unreadable, DigestMismatch, Changed,
    VersionFailed, VersionTimedOut, VersionStopped, Unsupported, NoHeldFileName, HardLinked, Spawn(std::io::ErrorKind),
}
```

- **Nothing runs before its digest is checked.** `Anchor::open` opens the
  path once, following symlinks (so a `path_override` through a Homebrew or
  `~/.local/bin` link works). It requires the opened file to be a regular
  file, streams its SHA-256 from that open file, and records its identity.
  When `expected_sha256` is given, a different digest is `DigestMismatch`,
  and the file is never run. Without one (a host's own executable), the
  caller reads `sha256()` and decides before calling `version`. `open` runs
  nothing.
- **`version`** runs the file through `spawn` with the given arguments, no
  input, at most 4 KiB of output read (256 bytes kept), and a 10-second
  limit, after which the child is stopped and reaped (`VersionTimedOut`). A
  non-zero exit or no output is `VersionFailed`. So the probe and the launch
  execute the same bytes by the same mechanism. `version_with` also gives
  the child a lease (a managed version's `.in-use`), and takes a `stop`:
  when it completes first, the child is stopped and reaped before the call
  returns `VersionStopped`. A probe dropped while its child runs leaves the
  child to its supervisor, which stops and reaps it.
- **`spawn` is the only way to launch**, the launcher seam. It never hands
  out a `Command` or the process, only a `SupervisedChild`: the supplier's
  pipes and a `Stop`. So nothing launched can outlive the file it checked,
  and no caller waits on, kills or reaps it. The `Anchor` holds the
  open file from `open` until `spawn` (and each `version`) has created its
  child, and the child's supervisor holds it from then until the child has
  been reaped, so the inode is never freed and its number given to another
  file while the child may still run it by name. Immediately before creating it, `spawn` checks the held file's
  identity again (`fstat` on Unix: `dev`, `ino`, size, mode, mtime and
  ctime, which change with any write); a difference is `Changed`. It never
  looks the original path up again. Per platform:
  - **macOS:** `open` uses `O_RDONLY`, `fstat` and the digest come from
    that descriptor, and `(dev, ino, size, mode, mtime, ctime)` is recorded.
    `spawn` re-checks `fstat` on the held descriptor and launches through
    Darwin's volume file system, `/.vol/<dev>/<ino>`, as SWBPIPE does:
    the kernel resolves the inode the anchor holds, not a name, so renaming
    or replacing a directory on the path, or pointing a symlink on it
    elsewhere, changes nothing. Renaming or unlinking the file itself changes
    its ctime, so the launch is `Changed` and nothing runs. If
    `/.vol` cannot resolve that inode (a volume without volfs support), the
    result is `Unsupported` and nothing is launched.
  - **Linux:** `open` uses `O_RDONLY`; `fstat` and the digest come from
    that descriptor. `spawn` re-checks `fstat` and executes the held
    descriptor through `/proc/self/fd/<fd>`, so no path is resolved at
    `execve`. If `/proc` is unavailable, the result is `Unsupported`. A file
    the kernel cannot execute from a descriptor, a `#!` script (its first two
    bytes, read with the digest), is `Unsupported` before any process is
    created.
  - **Windows:** `open` uses `CreateFileW` with `FILE_SHARE_READ` only (no
    `FILE_SHARE_WRITE`, no `FILE_SHARE_DELETE`), checks that the handle is a
    regular file, hashes through it, and resolves its final path with
    `GetFinalPathNameByHandleW` in the volume GUID namespace
    (`VOLUME_NAME_GUID`), so a symlink or reparse point on the way is
    resolved once, at `open`, and a drive letter mapped again later changes
    nothing. The handle stays open through every `version`
    and `spawn`, which call `CreateProcessW` on that final path. While the
    handle is held, the OS refuses any other open for writing, renaming or
    deleting, so the file at that path is the one hashed. If the handle
    cannot be taken with that sharing, or the final path cannot be
    resolved, `open` fails (`Unreadable` or `Unsupported`); if the process
    cannot be created while the handle is held, `spawn` fails as `Spawn`
    and never retries without it. The final path must name an `.exe` (in
    any case); anything else is `Unsupported` before any process is
    created, since process creation would complete a name without one, or
    run a `.bat` or `.cmd` through `cmd.exe`. No handle is made
    inheritable. Every child is created suspended
    (`CREATE_SUSPENDED`) and assigned (`AssignProcessToJobObject`) to an
    anonymous job (`CreateJobObjectW`) whose limit is
    `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. With a lease, a copy of the lease
    handle is then placed in it alone (`DuplicateHandle`, not inheritable).
    Only then are its threads resumed (`ResumeThread`, repeated for each
    thread until its previous suspend count is 0 or 1). Every thread is
    listed from one snapshot, and the snapshot closed, then each is opened
    (`OpenThread` with `THREAD_SUSPEND_RESUME` and
    `THREAD_QUERY_LIMITED_INFORMATION`) and checked to belong to the child
    (`GetProcessIdOfThread` equals its process id), all before the first is
    resumed. Until then the child is wholly suspended and its process handle
    held, so no listed thread exits on its own; once open and checked, each
    handle names that thread alone, and its id cannot be reused while it is
    held. A walk that ends on any error but
    `ERROR_NO_MORE_FILES`, no thread found, or a thread not opened or not
    the child's fails with nothing resumed. It runs no instruction outside
    its job or without its lease, and a process another thread creates
    meanwhile takes neither. The job stays, held by the child's supervisor
    with its limit set, for as long as the child is supervised: it is the
    child's process group. If the parent dies at any moment, before the
    child is resumed too, Windows closes the job handle and ends the child
    and everything it started, which releases the lease; nothing is left
    suspended or running holding it. A child that cannot be assigned, given
    its lease, or have its threads listed, opened and checked is ended
    before any of its code runs. Once its first thread is resumed, a child
    that fails after (a later thread not resumed) may already have begun to
    run. Either way it is terminated (`TerminateProcess`), its job closed
    with the limit still set, and waited for up to 5 seconds (`Spawn`). If
    that wait times out, its end has been requested both ways, but neither
    its exit nor the lease's release is confirmed when the call returns.

  When the platform's guarantee cannot be established, the call returns an
  `AnchorError` and launches nothing; it never falls back to a weaker
  launch.
- **A host launch wrapper.** A contained host may put a wrapper such as
  `sandbox-exec` in front of the launch (`SpawnSpec::wrapper`). Where the
  platform has no held-file name, that is `NoHeldFileName` before anything
  else is checked. Otherwise, after the identity check, `spawn` starts the
  wrapper's program with its arguments,
  then the held-file name, then the supplier's arguments, so the wrapper runs
  the file that was hashed and never the path it was opened by. On macOS the
  held-file name is `/.vol/<dev>/<ino>`. No other platform has one yet: Linux's
  `/proc/self/fd/<fd>` names a descriptor of the process that reads it, which
  the wrapper is not, and a Windows path would be opened again. There a wrapped
  launch is refused and nothing starts. The wrapper is the supplier as
  the supervisor sees it: it leads the process group, what it runs is in that
  group, and the environment, folder, streams and lease of the `SpawnSpec` are
  its own (a cleared environment gives it only the named variables). The
  wrapper binary is trusted by the host and lies outside the digest claim:
  `Anchor` checks only the file it holds, and the wrapper's program is started
  as named.

  `canonical_path` is the path macOS resolves the held descriptor to
  (`F_GETPATH`), which is what a sandbox matches when the `/.vol` name is
  executed, so a deny-by-default profile allows exactly it. It is read again on
  each call, and the identity is checked after it is read, so it is `Changed`
  wherever `spawn` would be: an unlinked or renamed file keeps its old name,
  which a decoy may hold, and either changes its ctime. A file with more than
  one name (hard links) is `HardLinked`: executed through `/.vol`, the sandbox
  checks whichever name the kernel last looked the inode up by, which any
  lookup through another name changes, so no one path can be promised. A host reads it
  after the last move of a folder on the path and just before `spawn`: a
  profile built from a path read before such a move allows a path that no
  longer names the held file, and the wrapped launch is denied, never run
  elsewhere. Every target without a held-file name gives `NoHeldFileName`.
- **One supervisor.** Each launched child has a supervisor, a thread of its
  own that needs no async runtime, and nothing else waits on, kills or reaps
  the child. It starts the child in a process group of its own (`setpgid` on
  Unix; the job above on Windows), so what the child starts is in that group
  too. When a `Stop` is asked for, when the child ends on its own, and when
  the `SupervisedChild` and every `Stop` taken from it have been dropped, the
  supervisor ends the whole group while the child is still unreaped, only
  then reaps it, and tells its end only once it holds nothing more of it:
  - **Unix:** it waits with `waitid(P_PID, …, WEXITED | WNOWAIT)`, which
    leaves the ended child unreaped, so its pid, and with it the group's id,
    cannot name anything else. It sends the group `SIGKILL` (`killpg`),
    again for as long as a member is alive (a member a racing `fork` added
    included), then reaps the child with `waitpid`. A `Stop` signals the
    group under a lock the reap is made under, and every signal, a `Stop`'s
    and the supervisor's own, is sent only once a `waitid` that does not
    wait (`WNOHANG`) has said the child is still this process's own, running
    or unreaped. So no signal reaches an id that is free again.
  - **Windows:** it waits on the process handle and ends the job
    (`TerminateJobObject`; where that is refused it closes the job, which
    ends what is in it), then lets the process and the job handles go before
    it tells the child's end.
  - **What the operating system does not allow.** On Unix a process that
    has left the group (a session or a process group of its own) is not
    ended. A member still alive two seconds after it was killed is left to
    the system. If other code in the process has already reaped the child
    (a `waitpid` for any child, or `SIGCHLD` ignored), neither the child nor
    its group is touched again, by the supervisor or by a `Stop`, and its
    exit code is unknown. Only a reap by other code between that `waitid`
    and the signal after it, two system calls apart, is not seen.
- **The test double.** With the Cargo feature `test-double`,
  `SupervisedChild::double()` gives a `SupervisedChild` with no process
  behind it, under the same supervisor, and a `Double` holding the other
  ends of its pipes, which can end it as if it had exited. The feature is
  for tests: a release build (Cargo's release profile or one that inherits
  from it, whatever its debug assertions), and any build without debug
  assertions, does not compile with it on.
- **The boundary.** On macOS and Linux an unprivileged process cannot stop
  another process from writing a file it may write. A process with write
  permission (the same user changing the mode first, or root), or one that
  already held a writable descriptor to that inode before `open`, can change
  the bytes in place between the digest and `execve`; `Changed` catches a
  write before the last `fstat`, not one after it. The managed installs
  narrow this: a release is staged in a private folder and made read-only
  (`0555`; the read-only attribute on Windows) before it is promoted
  (`docs/harnesses.md`), so ordinary writes fail without a deliberate
  change of mode. Windows enforces the guarantee for as long as the handle
  is held.
