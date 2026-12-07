# Embedding under containment

Part of the engine's design ([PRD.md](PRD.md)). Designed 2026-11-22 for SWBPIPE,
revised after five rounds of review. Step 1 (the core), step 2 (calls,
`calls.rs`) and step 3 (the shared containment and terminal-cause interface,
at the end, for v0.4.0) are built. The types below are step 3's; where step 3
changes what steps 1 and 2 did, its section says how.

SWBPIPE runs one Codex per session, with one ephemeral thread, no built-in
capability, and remote control off; any built-in activity ends the session.
Its host spawns, frames, observes and reaps Codex. The engine speaks JSON-RPC
over the host's transport.

**A separate engine.** `EmbeddedEngine` lives in `crates/embedded` (crate
`chirality-engine-embedded`, re-exported as `chirality_engine::embedded`):
- `lib.rs`: the handle, its methods and the close step;
- `types.rs`: the public types;
- `budget.rs`: charges, guards and `max_bytes`;
- `wire.rs`: the pre-scan, the visitors and the writer;
- `consumer.rs`: the consumer's poll, routes and turn rules;
- `replies.rs`: responses and the facts they report;
- `slots.rs`: the reply slots and a caller's wait;
- `calls.rs`: the record, admission and answers;
- `activity.rs`: item and turn activity (step 3);
- `cause.rs`: the terminal cause, the strict policy and the drain (step 3).

The shared probe, launch anchor and supervisor (step 3) are a crate of their
own, `crates/anchor` (`chirality-engine-anchor`), which a host depends on
directly.

Each file stays under 600 lines. The engine shares none of the ordinary
engine's structure (`Inner`, the store, `turns`, `calls`, the broadcast,
`AppTools`, `Snapshot`, `Event`). It also does not use `protocol.rs`, whose
types build `Value`s and tagged-enum buffers. The ordinary engine and
`packages/ui` are untouched.

```rust
impl EmbeddedEngine { // not Clone; dropping it closes
    pub fn new(config: EmbeddedConfig) -> Result<(EmbeddedEngine, EmbeddedEvents), EmbeddedError>;
    pub const fn max_bytes(limits: &EmbeddedLimits) -> u64; // the host reserves this before `new`
    pub async fn connect(&self) -> Result<(), EmbeddedError>;
    pub async fn open_thread(&self, options: &ThreadOptions) -> Result<OpenedThread, EmbeddedError>;
    pub async fn send_text(&self, text: &str) -> Result<TurnId, EmbeddedError>;
    pub async fn interrupt(&self) -> Result<(), EmbeddedError>;
    pub fn call_live(&self, call: &CallRef) -> bool;
    pub fn answer(&self, call: &CallRef, success: bool, text: &str) -> Result<(), EmbeddedError>;
    pub fn remote_control(&self) -> Option<RemoteControl>;
    pub fn finished(&self) -> Finished; // Future<Output = ()> + Clone + Send + 'static
    pub fn close(&self);                 // idempotent; never lowers the cause
    pub fn close_with_cause(&self, code: u32);                // step 3
    pub fn terminal_cause(&self) -> Option<TerminationCause>; // step 3
}
impl EmbeddedEvents {
    pub async fn recv(&mut self) -> Option<EmbeddedEvent>; // None after `Closed`
    pub fn try_recv(&mut self) -> Result<EmbeddedEvent, tokio::sync::mpsc::error::TryRecvError>;
}
pub struct EmbeddedConfig {
    pub transport: HostTransport,
    pub work_dir: PathBuf,
    pub namespace: String,
    pub namespace_description: String, // SWBPIPE's: "SWBPIPE tools."
    pub tools: String,                 // the namespace's `tools` array as JSON, sent as is
    pub limits: EmbeddedLimits,
    pub policy: EmbeddedPolicy,        // step 3; `Permissive` is the engine of steps 1 and 2
}
pub struct HostTransport { // one message per frame, no newline
    pub from_codex: tokio::sync::mpsc::Receiver<String>,
    pub to_codex: tokio::sync::mpsc::Sender<String>,
}
pub struct EmbeddedLimits {   // `new` refuses values outside these ranges
    pub pending_calls: u32,   // 1..=16
    pub calls_per_turn: u32,  // 1..=1,024 requests from Codex, refused ones included
    pub argument_bytes: u32,  // 1..=65,536 of a call's raw arguments
    pub result_bytes: u32,    // 1..=65,536 of an answer's text, in UTF-8
    pub event_bytes: u32,     // 256 KiB..=16 MiB of unread events' strings
}
pub enum EmbeddedError {
    Invalid { reason: &'static str },     // nothing was written, and nothing changed
    Codex { code: i64, message: String }, // a message over 1 KiB faults
    Closed { cause: TerminationCause },   // step 3
}
pub enum Fault { InvalidFrame, RepeatedId, TooManyRequests, WrongTurn, OverBudget } // the transport's ends are `TransportEnd`
```

`new` validates its input and keeps nothing it refuses:
- `namespace` matches `^[a-zA-Z0-9_-]+$`, is at most 64 bytes, and is not
  `mcp`, `mcp__…` or one of Codex's fourteen reserved names.
- `namespace_description` is at most 1,024 characters.
- `tools` is a JSON array of 1 to 64 objects. Each `name` matches the same
  pattern, is at most 128 bytes, is unique, and is not `mcp…`. The array is
  read with the visitors below.
- `work_dir` is absolute, UTF-8, non-empty and at most 1,024 bytes.
- Every string's capacity fits its bound (`tools` 128 KiB, the description
  4 KiB), so a short string with a large capacity is refused.

**Frames.** The host owns line framing, duplicate keys and numeric fidelity.
Its 128 KiB includes the newline both ways, so a frame's text is at most
131,071 bytes.

A valid frame is one JSON object, nested at most 127 deep, that is exactly
one of these:
- a request: an `id` that is an integer or an identity, a `method` that is an
  identity, optional object `params`, and no `result` or `error`;
- a notification: a `method` that is an identity, optional object `params`,
  and no `id`, `result` or `error`;
- a response: an integer `id` in flight, no `method` or `params`, and exactly
  one of `result` or an `error` with an integer `code` and a string
  `message`.

Other members are ignored, and anything else faults. An identity is a
non-empty string of at most 256 bytes, unescaped, with no control
characters, as SWBPIPE defines it. RPC ids, `callId`s, and thread, turn and
item ids are identities: Codex passes a provider's `callId` through, and one
with `"` or `\` arrives escaped.

**Decoding** never unescapes through serde_json, and never uses
`#[derive(Deserialize)]` on a frame.
1. A pre-scan, allocation-free, checks the length and the depth. `new` runs
   it on `tools` too.
2. Hand-written visitors read every key and value as `&RawValue`
   (`serde_json`'s `raw_value` feature, enabled in step 1).
3. A key is matched on its raw text, so an escaped key matches nothing.
4. An identity, `model`, `modelProvider`, `cwd` and an error's `message` are
   unescaped by the engine's own decoder into a fixed stack buffer (256
   bytes; 1,024 for `cwd` and `message`). The decoder handles `\"`, `\\`,
   `\/`, the five control escapes and `\u` pairs, and stops at the buffer's
   end. Only then is the string owned. A `message` may hold control
   characters; an identity may not.
5. Codex's own constants are taken only without escapes, since none
   contains `"`, `\` or a control character. These are `method`, `item.type`,
   `status.type`, `turn.status`, `approvalPolicy`, `sandbox.type` and remote
   control's `status`; an escaped or unknown one is `Other`.
6. Integers (`id`, `error.code`) are parsed from the raw text by the engine,
   not by serde_json, whose `float_roundtrip` feature (enabled in SWBPIPE's
   workspace) puts long digit runs in its scratch.
7. A string out of bound faults when it is a frame's, reply's or turn's
   required identity or an error's `message`, and is `Other` for a reported
   fact. A `callId` out of bound makes its call `Refused`, as below.

So serde_json's scratch holds only `ignore_value`'s nesting stack, at most
127 bytes. The engine writes through one writer: a buffer of 131,071 bytes,
allocated once, that refuses a frame past it without allocating.

**One consumer.** The engine's one task, spawned in `connect`, takes each
frame from `from_codex` and handles it before the next, never awaiting.
Methods run in their caller's task.
- Each method has one slot in the engine's state. A call holds the slot from
  its request until its future takes the reply, or until the future is
  dropped. The reply waits in the slot, not in a channel. So a method is in
  flight while its reply is uncollected, and a second call is `Invalid`.
- A caller that drops its future after the reply arrived frees the slot. One
  that drops it before keeps the method in flight: the slot holds the RPC id
  until the reply arrives, which is then discarded and frees the slot. So at
  most four RPC ids are ever pending, one per slot.
- **`connect`** writes `initialize` with `clientInfo` and `capabilities:
  {experimentalApi: true}`, which `thread/start`'s `environments` needs. The
  consumer writes `initialized` when it applies the reply. `connect` can be
  called once; a second call is `Invalid`, even after a cancelled first one.
  The same holds for `open_thread`.
- **Replies.** A reply's effect is applied before its caller completes:
  - the thread `thread/start` returned;
  - the turn `turn/start` returned, which must have an identity `turn.id`
    and `status: "inProgress"`, or the frame faults.
- **A turn** runs from its reply to its `turn/completed`. It is not admitted
  if `turn/completed` or `thread/closed` came first. A `turn/completed` still
  `inProgress` faults.
- **`send_text`** is `Invalid` unless all of these hold:
  - the latest `RemoteControl` is `Disabled`;
  - a thread is held and open;
  - no turn runs;
  - no call is pending;
  - no RPC is in flight.

  So there is no steering and no queue. A deadline for remote control is the
  host's; `remote_control()` shows the state.
- **`interrupt`** is `Invalid` unless a turn runs and no `turn/interrupt` is
  in flight. It returns on Codex's reply.

**Calls go through the stream.** The host answers them; there is no handler.
- **The record.** Every request counts toward `calls_per_turn`. Before
  dispatch, its RPC id and any valid `callId` go in the record, which is
  preallocated. A repeat, or a request past the count, faults, even outside a
  turn. A newly admitted turn clears the record.
- **Admission.** An `item/tool/call` becomes `Call` only if all of these
  hold:
  - its `callId` is an identity;
  - it names the namespace and one of its tools;
  - it is in the running turn on the held thread;
  - its `arguments` are present (`null` too, as its raw text) and within
    `argument_bytes`;
  - fewer than `pending_calls` are pending.
- **Refusal.** Any other request, including a call without a valid `callId`,
  becomes `Refused`. Then `{"id": …, "error": {"code": -32601, "message":
  "not supported by this client"}}` is written.
- **Generations.** Each admitted call's `CallRef` carries a generation the
  engine issues, never repeated in a session. Codex may reuse an ended turn's
  id, an RPC id and a `callId` in a later turn, and the record is cleared
  between them, so the ids alone do not name a call; the generation does.
- **Answers.** `answer` writes `{"id": …, "result": {"contentItems":
  [{"type": "inputText", "text": …}], "success": …}}`.
  - It is `Invalid` if the text is over `result_bytes`, or the encoded frame
    is over 131,071 bytes; the call stays pending. A 65,515-byte text, for
    example, makes a 65,710-byte line and is written.
  - It is `Invalid` for a retired call, and writes nothing then. Close
    retires every call, so after close a call the engine issued is
    `Invalid` too; only a call it never issued is `Closed`.
- **Retirement.** A call is retired by its answer, or by any of these:
  - an `item/completed` of type `dynamicToolCall` whose `item.id` is its
    `callId`, in the running turn;
  - its turn's `turn/completed`;
  - `thread/closed`;
  - close.

  On interrupt, Codex completes the call's item as `failed` before it
  replies, and ignores a late answer.
- **The host's check.** It calls `call_live` when it dequeues a `Call`,
  before starting work. A call retired by then, for example by a Stop, is not
  live, so the host never starts work on it. Work already started may end in
  an `Invalid` answer.

Calls are events in wire order, so the host never answers one it reads after
an event that ends its session.

**Events.**

```rust
// All `Serialize` with `rename_all = "camelCase"`; `EmbeddedEvent` is tagged
// `kind` (`rename_all_fields = "camelCase"`), `RpcId` untagged.
pub enum EmbeddedEvent {
    RemoteControl { status: RemoteControl },
    Notification { method: Method, turn: Option<TurnId>, item: Option<ItemRef>,
                   activity: Option<ItemActivity>, status: Option<String>, json: String },
    Call { call: CallRef, tool: String, arguments: Box<str> },
    Refused { method: String, thread: Option<String>, reason: RefusalReason, json: String },
    Unheld { method: String, thread: String, json: String },
    Unmapped { method: String, thread: Option<String>, json: String },
    Closed { cause: TerminationCause },
}
pub struct CallRef { pub rpc_id: RpcId, pub call_id: String, pub turn: TurnId, pub generation: u64 }
pub enum RpcId { Integer(i64), Text(String) }
pub struct ItemRef { pub id: String, pub item_type: Option<String> } // deltas carry no type
pub enum RemoteControl { Disabled, Connecting, Connected, Errored, Other }
pub enum Method {
    ThreadStarted, ThreadStatus, ThreadClosed, TokenUsage, RateLimits,
    TurnStarted, TurnCompleted, ItemStarted, ItemCompleted,
    AgentMessageDelta, ReasoningSummaryDelta, ReasoningSummaryPart, ReasoningDelta,
    Retrying, Error, Warning, ConfigWarning,
}
```

- `json` is `params` as sent, or `{}` when they are absent.
- `arguments` is their raw text.
- `method`, ids and `thread` are identities. `status` and `item_type` are at
  most 64 bytes.
- Only SWBPIPE's Rust host consumes these, so they have no ts-rs bindings.

Each frame from Codex gets the first of these that applies, and only it:
1. **A fault:** an invalid frame, a repeated RPC id or `callId`, or a request
   past the count.
2. **A response:** its caller.
3. **An admitted `item/tool/call`:** `Call`.
4. **Any other request:** `Refused`.
5. **A notification whose `threadId`, `thread.id` or `conversationId` is an
   identity other than the held thread's** (or any, before one is held):
   `Unheld`. A `null` is no thread.
6. **`remoteControl/status/changed` with a string `status`:** `RemoteControl`
   (`Other` for one the engine does not know).
7. **A turn notification on the held thread naming a turn the turn rule
   forbids:** a fault (`WrongTurn`). The turn rule admits only the running
   turn, the last ended one, or, with a `turn/start` in flight, the first new
   one.
8. **A method below whose fields decode, with the thread as required:**
   `Notification`.
9. **Anything else:** `Unmapped`.

| Method | From | Required besides `params` |
| --- | --- | --- |
| `ThreadStarted` | `thread/started` | `thread.id` = held |
| `ThreadClosed` | `thread/closed` (revokes the thread) | `threadId` = held |
| `ThreadStatus` | `thread/status/changed`, its only route (`idle` does not end the turn) | `threadId` = held, `status.type` |
| `TokenUsage` | `thread/tokenUsage/updated` | `threadId` = held, `turnId` |
| `RateLimits` | `account/rateLimits/updated` | none |
| `TurnStarted`, `TurnCompleted` | `turn/started`, `turn/completed` | `threadId` = held, `turn.id`, `turn.status` |
| `ItemStarted`, `ItemCompleted` | `item/started`, `item/completed` | `threadId` = held, `turnId`, `item.id`, `item.type` |
| the deltas | `item/agentMessage/delta`, `item/reasoning/{summaryTextDelta, summaryPartAdded, textDelta}` | `threadId` = held, `turnId`, `itemId` |
| `Retrying`, `Error` | `error`, by `willRetry` | `threadId` = held, `turnId` |
| `Warning`, `ConfigWarning` | `warning`, `configWarning` | `threadId` held, `null` or absent |

**SWBPIPE's rule**, which the host applies:
- **These don't end the session:**
  - `RemoteControl` `Disabled`;
  - `ThreadStarted`, `TurnStarted`, `TurnCompleted`;
  - `ThreadStatus` `active` or `idle`;
  - `ItemStarted` and `ItemCompleted` of `userMessage`, `agentMessage`,
    `reasoning` or `dynamicToolCall`;
  - the deltas;
  - `Call`;
  - `TokenUsage`, `RateLimits`, `Retrying`.
- **Exactly these end it:**
  - any other `RemoteControl` or `ThreadStatus` status;
  - `ThreadClosed`;
  - `Error`;
  - `Warning` and `ConfigWarning` (the recorded closed set is empty; the
    code-mode-host warning is a `Warning`);
  - any other item type;
  - `Refused`, `Unheld`, `Unmapped`, `Closed`.

**The thread.**

```rust
pub struct ThreadOptions {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub base_instructions: Option<String>,
    pub policy: ThreadPolicy,
}
pub struct ThreadPolicy { pub sandbox: SandboxMode, pub approval: ApprovalPolicy }
pub enum SandboxMode { ReadOnly, WorkspaceWrite, DangerFullAccess }
pub enum ApprovalPolicy { Untrusted, OnRequest, Never }

/// Each as Codex reported it in the `thread/start` reply.
pub struct OpenedThread {
    pub thread: ThreadId,                  // result.thread.id, an identity, else a fault
    pub approval_policy: Reported<String>, // result.approvalPolicy
    pub sandbox_type: Reported<String>,    // result.sandbox.type
    pub network_access: Reported<bool>,    // result.sandbox.networkAccess
    pub ephemeral: Reported<bool>,         // result.thread.ephemeral
    pub environments: Reported<u32>,       // result.thread.environments, counted, not kept
    pub model: Reported<String>,           // result.model
    pub model_provider: Reported<String>,  // result.modelProvider
    pub cwd: Reported<String>,             // result.cwd
}
/// `Absent`: missing or `null`. `Other`: present but not of this type, a string
/// over 256 bytes once unescaped (1,024 for `cwd`), or a constant with an escape.
pub enum Reported<T> { Absent, Value(T), Other }
```

- When `result.sandbox` is missing or `null`, both sandbox facts are
  `Absent`; when it is not an object, both are `Other`.
- `model`, `modelProvider` and `cwd` also appear under `result.thread`.
- `thread/start` carries:
  - `model`, `modelProvider` and `baseInstructions` when given;
  - `cwd` (`work_dir`) and `ephemeral: true`;
  - the policy's `sandbox` and `approvalPolicy`;
  - `environments: []`;
  - `dynamicTools: [{"type": "namespace", "name", "description", "tools"}]`.
- Nothing else in the reply is kept.

**Close and finished.** On the wire, close is the end of `to_codex`: the
engine drops its only sender, and Codex exits at the end of its input. No RPC
comes first. At the Tested Version, `thread/archive` refuses an ephemeral thread, and
`thread/unsubscribe` leaves it loaded.

The engine has two locks, always taken writer first, then state. Close, a
fault, or a failed `try_send` inside any method or the consumer, runs the same
close step with both locks held, so it never locks re-entrantly. The close
step, synchronous and awaiting nothing:
- marks the engine closed, so nothing more is published or written;
- takes `to_codex` (before `connect`, the whole `HostTransport`);
- for a `TransportEnd`, drains the frames already ready (step 3);
- latches the highest cause;
- fails pending callers with `Closed`, and retires every call;
- drops these guards: the configuration, the writer buffer, the record, the
  unread events, the event ring and `from_codex`;
- aborts the consumer;
- puts `Closed { cause }` in its own slot.

Once closed, the close step only raises the latched cause.

Faults are fixed codes, never supplier text. A full or closed `to_codex`
faults at the next `try_send`, so an idle loss is noticed at the next write.

- **`finished()`** resolves once the consumer task has ended and every charge
  outside the fixed row is released. The consumer drops the frame in hand
  before it signals its end.
  - The host can await `finished()` while holding an undrained
    `EmbeddedEvents`. `Closed` stays readable without holding completion.
  - The fixed row goes when the last of `EmbeddedEngine`, `EmbeddedEvents`
    and `Finished` drops.
- **Replies stay in their slots,** at most four of at most 4 KiB, until
  their futures take them. Close empties the slots, so an unpolled caller
  never holds `finished()`. Such a caller then gets `Closed`.
- **Frames left in `from_codex`** are freed with the receiver, which the
  state owns from `connect` and the close step drops.
- **Frames in `to_codex`** are the host's. After `Closed` it discards them,
  closes Codex's stdin, then waits for and reaps Codex. The engine's
  completion does not cover that.

**Memory.** Every byte the engine holds is charged before it is allocated,
at SWBPIPE's prices. Each allocation costs its class, the next power of two
of at least 16 bytes, with old plus new counted while it grows. A charge past
`max_bytes(&limits)` faults. Who pays:
- **A frame** is the host's until `recv` returns it. It is then the engine's,
  at its capacity's class, until decoding ends; a capacity over 128 KiB
  faults.
- **Decoding** owns the nesting stack and its facts. Facts are at most
  2,304 bytes of strings, for `open_thread`'s reply, and they move into the
  event or reply.
- **An event** is the engine's until `recv` returns it. It costs its strings'
  classes against `event_bytes`, plus a slot in the event ring. The ring is a
  preallocated buffer of `event_bytes / 512` slots of 128 bytes, charged once
  at `new`, which never grows. A full ring faults.
- **What the engine writes** is built in the writer buffer. The exact copy
  sent is the engine's until `try_send` succeeds.

| Charge | Bound | SWBPIPE |
| --- | --- | --- |
| The frame in hand | 128 KiB | 128 KiB |
| Decoding: nesting stack and facts | 4 KiB | 4 KiB |
| The event ring | class(`event_bytes` / 512 × 128) | 256 KiB |
| Unread events' strings | `event_bytes` | 1,024 KiB (theirs to set) |
| The record: preallocated 56-byte entries, and two identities per request | class(`calls_per_turn` × 56) + `calls_per_turn` × 512 | 576 KiB |
| Replies until collected, one slot per method | 4 × 4 KiB | 16 KiB |
| The writer buffer and one copy being sent | 2 × 128 KiB | 256 KiB |
| Configuration until `open_thread` writes it: tools, description, `work_dir` | 128 + 4 + 1 KiB | 133 KiB |
| Fixed: control block, consumer task, terminal slot, namespace, tool names | 64 KiB | 64 KiB |
| **Sum** | | **2,457 KiB** (2,515,968 bytes) |

Step 1's counting-allocator test drives adversarial frames down every path:
- depth 127 and 128;
- escaped keys, identities and constants;
- replies left uncollected across repeated calls;
- a ring filled, drained and refilled with different payload sizes;
- close on every path, before and after `connect`.

Step 2 adds calls to it:
- the recorded call, answered with 65,515 bytes, and the recorded interrupt;
- calls pending and answered at their largest arguments and text;
- a full record of refused requests with 256-byte identities, then one more.

It counts the engine's allocations at classes, old plus new, and fails above
`max_bytes`. Another test checks that an event is at most 128 bytes (so a call's
`arguments` are a `Box<str>`).

**Established at 0.171.0.** These runs used scratch homes, plugins
off, a loopback stub provider, `timeout` and a dummy relay variable. They used
no credential and left nothing running.

- **The exact launch** is SWBPIPE's, rebuilt from its source with
  `--strict-config` (Seatbelt: `deny default`, `deny process-fork`, TCP only
  to the stub). Codex ran turns and exited 0. Seatbelt logged no denied fork
  or exec. That shows none was attempted, not that one would be harmless.
- **`thread/start` needs two things** (review probes). Without
  `experimentalApi`, it is refused with −32600 ("thread/start.environments
  requires experimentalApi capability"). Without the namespace's
  `description`, it is refused with −32600 ("missing field `description`").
- **The recorded configuration** is SWBPIPE's file with three changes:
  - a one-entry `model_catalog_json`, which replaces the bundled list;
  - `[agents] enabled = false` in place of `multi_agent = false`;
  - the two skills tables, off.

  An entry needs `slug`, `display_name`, `supported_reasoning_levels`,
  `shell_type`, `visibility`, `supported_in_api`, `priority`,
  `support_verbosity`, `truncation_policy` and
  `experimental_supported_tools`. It also needs an instruction source:
  `base_instructions`, which SWBPIPE uses, or
  `model_messages.instructions_template`. Without one, Codex stops before
  initialising. The recorded entry adds `tool_mode: "direct"` and
  `apply_patch_tool_type: null`.
- **It offers the namespace only.** For `gpt-6.2-sol` (bundled) and
  `swbpipe-relay-model` (not), every request's only tool was `swbpipe` with
  SWBPIPE's seven, with no warning and no skills listed.
  - `apply_patch_tool_type: "freeform"` adds `apply_patch`.
  - `tool_mode: "code_mode"` adds the code-mode-host warning.
  - SWBPIPE's file as it is warns that `[features].multi_agent` is
    deprecated.

  The namespace offer was recorded again at `0.174.0` in
  `crates/embedded/fixtures/codex/swbpipe-namespace-offer.json` (sha256
  `8aa988e336a7172f42914cc1b342ea81f354eff94e8e06efba34184194e876ac`), with
  `builtIns: []` and `warnings: []`. The relay compares a request's other
  tools with `builtIns`, and the namespace's names and descriptions with its
  catalogue.
- **Codex reduces the schemas it sends.** It drops length, range, pattern and
  item-count bounds, turns `const` into `enum`, and replaces some nested
  schemas with `{}`. `swbpipe_propose_operations` goes from 6,454 to 1,706
  bytes of compact JSON. The host's own check of the arguments is what holds
  them.
- **A turn** goes in this order:
  - `active` and `turn/started`;
  - the items, and any call;
  - token usage and rate limits;
  - `idle`, then `turn/completed`.

  A stream cut short adds `error` with `willRetry: true`, with no status
  change. A failed stream gives `systemError`, then `error` with `willRetry:
  false`.
- **Close.** Ending Codex's stdin mid-turn exited 0 in 2.9–3.4 ms over five
  runs, for this setup.
- **Remote control: the variable's effect is unverified.** Without sign-in,
  Codex reports `"disabled"` after its `initialize` reply, with the variable
  or without.
- **`--strict-config`** exits 1 on an unknown key or malformed TOML.

**Not observed:**
- the variable's effect, which needs a sign-in;
- a `thread/closed` from Codex.

## Step 3 — Shared containment & terminal-cause interface

Designed with the owner (2026-12-03) for v0.4.0, and built: the probe and
anchor (`chirality_engine_anchor`), the typed classifications, the
opt-in policy, the terminal cause and the drain. A breaking change to the
types of steps 1 and 2, with no deprecated forms kept. It moves into the
engine what each contained host would otherwise rebuild, and adds no copy of
supplier text. The classification, policy and cause types below
(`RefusalReason`, `ItemActivity`, `BuiltInToolKind`, `EmbeddedPolicy`,
`TerminationCause` and its parts, `AnchorError`) are `Copy` and hold fixed
codes only. `Probe` and `Anchor` are not: they own a path, a string and an
open file.

**Shared probe, launch anchor and supervisor.** A crate of its own,
`crates/anchor` (`chirality-engine-anchor`), which the ordinary engine and
`crates/embedded` depend on, so contained hosts and the managed harnesses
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

**Codex's wire at its Tested Version (0.174.0).** Recorded in
`crates/embedded/fixtures/codex/`:
- `item/started` and `item/completed` of a `dynamicToolCall` carry
  `item.namespace` (nullable) and `item.tool`. The request
  `item/tool/call` carries `callId` equal to that `item.id`.
- `turn/started` carries `turn.items: []` (`itemsView: "notLoaded"`).
  A completed turn's `turn/completed` carries a summary
  (`itemsView: "summary"`) that can omit the turn's tool calls; at the Tested Version
  each of the four held the agent's message only. The interrupted turn's
  `turn/completed` carries `itemsView: "notLoaded"` and `items: []`.
- At the Tested Version, `Turn` requires `items` to be an array.

So a turn's activity describes only the items its notification carries.
Item notifications are what a strict host relies on.

**Typed wire classifications.** The host never parses `json` again to learn
what the engine already read. `size_of::<EmbeddedEvent>() <= 128` holds.

```rust
pub enum EmbeddedEvent {
    Refused { method: String, thread: Option<String>, reason: RefusalReason, json: String },
    Notification { method: Method, turn: Option<TurnId>, item: Option<ItemRef>,
                   activity: Option<ItemActivity>, status: Option<String>, json: String },
    Closed { cause: TerminationCause },
    // the others as above
}
pub enum RefusalReason {
    UnsupportedMethod,   // a request that is not `item/tool/call`
    InvalidCallId,       // its `callId` is not an identity
    MissingToolIdentity, // no `namespace` or `tool`
    ForeignTool,         // another namespace, or a tool not in it
    WrongContext,        // not the running turn on the held, open thread
    MissingArguments,
    ArgumentTooLarge,    // over `argument_bytes`
    PendingLimit,        // `pending_calls` already pending
}
pub enum ItemActivity {
    Conversation,
    CatalogToolCall,
    ForeignToolCall,
    BuiltInTool(BuiltInToolKind),
    UnrecognizedToolCall,
    Other,
}
pub enum BuiltInToolKind {
    Command, FileChange, Mcp, WebSearch, ImageView, ImageGeneration, Subagent, OtherToolCall,
}
```

**Requests.** Each is recorded first, as built: a repeated identity or one
request too many is `Protocol(RepeatedId)` or `Protocol(TooManyRequests)`,
before any admission check. Then the checks run in the order
`RefusalReason` lists them, and a refusal's reason is the first that fails.
`UnsupportedMethod` comes before `InvalidCallId` on purpose: a request that
is not a tool call is named as such, whatever its `callId`. (The built
`admit` reaches the method test only with a valid `callId`; the order is a
new diagnostic, and the refusal written is the same either way.)

**Items.** Every type at the Tested Version is classified deliberately:

| `item.type` at 0.174.0 | `ItemActivity` |
| --- | --- |
| `userMessage`, `agentMessage`, `reasoning` | `Conversation` |
| `dynamicToolCall` with the configured `namespace` and one of its tools | `CatalogToolCall` |
| `dynamicToolCall` with another or `null` namespace, or another tool | `ForeignToolCall` |
| `commandExecution` | `BuiltInTool(Command)` |
| `fileChange` | `BuiltInTool(FileChange)` |
| `mcpToolCall` | `BuiltInTool(Mcp)` |
| `webSearch` | `BuiltInTool(WebSearch)` |
| `imageView` | `BuiltInTool(ImageView)` |
| `imageGeneration` | `BuiltInTool(ImageGeneration)` |
| `collabAgentToolCall`, `subAgentActivity` | `BuiltInTool(Subagent)` |
| `functionCallOutput`; an unknown type ending in `ToolCall` | `BuiltInTool(OtherToolCall)` |
| `plan`, `contextCompaction`, `sleep`, `hookPrompt`, `enteredReviewMode`, `exitedReviewMode` | `Other` |
| any other type | `UnrecognizedToolCall` |

- **On `item/started` and `item/completed`** `activity` is the item's. An
  escaped or missing `item.type` there stays as built (`consumer.rs:520`):
  the frame is `Unmapped`, which a strict host ends on.
- **On `turn/started` and `turn/completed`** the scan reads every item in
  `turn.items` independently and keeps the highest:
  1. `ForeignToolCall`, `BuiltInTool`, `UnrecognizedToolCall` (the
     boundary kinds), the first in wire order among them;
  2. `Other`;
  3. `CatalogToolCall`;
  4. `Conversation`.

  So a plan followed by a command is `BuiltInTool(Command)`. `items: []`
  gives `None`. An omitted `items` key (no `items` in `turn`) gives `None`,
  so a later turn summary that leaves the field out still reads. A present
  `items` that is not an array, `null` included, is malformed and gives
  `UnrecognizedToolCall`, as do an entry that is not an object and an entry
  whose `type` is missing or escaped.
- The scan reads `type` as a constant and a tool call's `namespace` and
  `tool` into stack buffers, compared with the configured names; nothing is
  unescaped through serde_json and nothing is allocated. It lives in its own
  module (`activity.rs`), called from `consumer.rs`, which keeps that file
  under 600 lines. An item's activity is classified the same way.

**Opt-in policy.**

```rust
pub struct EmbeddedConfig {
    pub policy: EmbeddedPolicy, // default `Permissive`
    // the others as above
}
pub enum EmbeddedPolicy {
    Permissive,
    StrictCatalogOnly { require_remote_control_disabled: bool },
}
```

`Permissive` is the built engine: every event goes to the host, which applies
its own rule; a refused request is written to Codex as `-32601` and
published as `Refused { reason }`. `StrictCatalogOnly` is SWBPIPE's rule
above, applied by the consumer as each frame is classified, so a violation
closes the engine at once with a typed cause:
- `RemoteControl` other than `Disabled`, when
  `require_remote_control_disabled`: `Boundary(RemoteControlNotDisabled)`.
  With it `false`, such a status does not close the engine; `send_text`
  still requires `Disabled`, as built.
- an item or turn whose activity is `ForeignToolCall` or `BuiltInTool`:
  `Boundary(ForeignOrBuiltInTool)`; `UnrecognizedToolCall`:
  `Boundary(UnrecognizedToolActivity)`; `Other`:
  `StrictPolicy(OtherItem)`.
- a request refused as `ArgumentTooLarge`: `Boundary(ArgumentTooLarge)`;
  refused for another reason: `StrictPolicy(Refused(reason))`.
- any other ending event (`Unheld`, `Unmapped`, `ThreadClosed`, a status
  other than `active` or `idle`, `Error`, `Warning`, `ConfigWarning`):
  `StrictPolicy`, naming which.

A strict close publishes nothing for the violating frame and writes nothing
to Codex: a refused request is not answered with `-32601`, so no write can
fail. The host reads only `Closed { cause }`, and Codex sees its input end.

**The terminal cause.** `Option<Fault>` is replaced by one `TerminationCause`,
latched once and only ever raised.

```rust
pub enum TerminationCause {     // highest first
    External(u32),              // the host's own refusal, by its own code
    Boundary(BoundaryCause),
    Protocol(Fault),            // these two rank equal; the first stays
    StrictPolicy(PolicyViolation),
    Transport(TransportEnd),
    HostClosed,                 // `close()` or drop
}
pub enum BoundaryCause { RemoteControlNotDisabled, ForeignOrBuiltInTool, UnrecognizedToolActivity, ArgumentTooLarge }
pub enum PolicyViolation { Refused(RefusalReason), OtherItem, Unheld, Unmapped, ThreadClosed, ThreadStatus, Error, Warning, ConfigWarning }
pub enum Fault { InvalidFrame, RepeatedId, TooManyRequests, WrongTurn, OverBudget }
pub enum TransportEnd { InputEnded, OutputClosed, OutputFull }
pub enum EmbeddedError {
    Closed { cause: TerminationCause },
    // `Invalid` and `Codex` as above
}
impl EmbeddedEngine {
    pub fn close_with_cause(&self, code: u32); // closes, or raises the latched cause
    pub fn terminal_cause(&self) -> Option<TerminationCause>; // `None` while open
}
```

- A cause replaces the latched one only if it ranks higher. So
  `close_with_cause` after `close()` (the person pressed Stop just after a
  relay refused a model-facing tool offer) still records `External`, and a
  later `close()` never lowers it.
- `terminal_cause()` stays readable after close, for as long as the handle
  lives. `Closed` carries the cause at close; a cause raised after `Closed`
  was read is seen through `terminal_cause()`.
- The latch and the two methods live in their own module (`cause.rs`), which
  keeps `lib.rs` under 600 lines.

**Draining at the end of the pipe.** A frame Codex sent just before it hung
up must not be hidden by the end of its output.
- **One owner.** `from_codex` moves into `State`
  (`Option<mpsc::Receiver<String>>`) when `connect` takes the transport,
  before `initialize` is written. The consumer polls it with `poll_fn`: each
  poll takes both locks (writer, then state), calls `poll_recv`, and on a
  frame handles it before releasing them. Nothing is awaited while a lock is
  held, and no frame is ever held outside the locks. The consumer task keeps
  only its end-of-task signal.
- **Every path.** Any task that ends the engine with a `TransportEnd` runs
  the drain inside `close_step`, with both locks held, never awaiting:
  `OutputClosed` or
  `OutputFull` from `connect` (a failed `initialize`), `open_thread`,
  `send_text`, `interrupt`, `answer` or the consumer's own writes; and
  `InputEnded` from the consumer. For `InputEnded`, `poll_recv` returning
  `Ready(None)` means the channel is already empty, so that drain takes nothing; the
  drain matters for an output fault while frames are still queued.
- **Order in `close_step`.** It marks the engine closed and takes
  `to_codex` first, so nothing more is admitted, published or written. Then
  it drains, while the record, the thread, the turn and the configured names
  are still held for classification. Then it latches the highest cause, and
  only then drops the guards and the receiver (and with it any frame left)
  and aborts the consumer.
- **A finite set, never waiting.** The drain observes only the prefix of
  the queue that is already ready. It reads `len()` once when it starts and
  makes at most `min(len, max_capacity)` polls, each
  `poll_recv(&mut Context::from_waker(Waker::noop()))`. Not `capacity()`:
  that is the free slots, 0 on a full channel. The polls run inside one
  poll of `tokio::task::coop::unconstrained`, so Tokio's cooperative budget
  (128 polls a task) is off for the drain: a full 256-slot channel is not
  cut short at its 128th frame by a spurious `Pending`. It does not call
  `try_recv`: in the locked Tokio 1.54.1, `try_recv` can park the calling
  thread while a concurrent sender finishes publishing a slot it reserved,
  and `close_step` holds both engine locks. `Poll::Ready(Some(frame))` is
  classified (below). `Poll::Pending`, whether the queue is empty or its
  head slot is still being written by a sender, and `Poll::Ready(None)` end
  the drain at once. So neither `close_step` nor `finished()` ever waits on
  a sender, and a producer refilling the channel cannot extend the drain.
  The frames read before the stop still count toward the cause; a frame
  whose sender is still publishing it when the drain stops is never read.
- **Classify only.** Each frame is charged one at a time, at its class, under
  `FRAME_HAND`, decoded within the decoding row, and classified as above,
  then freed before the next. Requests are recorded, so a repeat still
  faults, and an admitted call counts as pending, so `pending_calls` and
  retirement apply as they would have. A reply takes its slot's RPC id, so
  a second reply to it faults. No `Call` is dispatched, no event published,
  nothing written, no slot filled.
- **The highest cause.** The drain keeps the highest-ranked cause it finds,
  the first one of equal rank, and goes through every ready frame in its
  set. It
  may stop at the first `Boundary`, which nothing from Codex outranks. A
  frame over `FRAME_HAND` or the budget raises `Protocol(OverBudget)`,
  which outranks the `TransportEnd`, and ends the drain at that frame, even
  when an earlier cause of equal rank stays latched.
- **`finished()`** still resolves only once the consumer task has ended and
  every charge outside the fixed row is released; each drained frame's
  charge is released before `close_step` returns.

**Memory.** No new allocation, and `max_bytes` does not change (2,515,968
bytes for SWBPIPE's limits):
- The event shape stays within 128 bytes: `Option<ItemActivity>` and
  `RefusalReason` are a byte each, `TerminationCause` 8 bytes.
- The turn scan runs `wire::pick` inside `wire::elements`, so two
  serde_json scratch stacks are live at once. `Shared::handle` precharges
  `VALIDATION_NESTING` (320 bytes, the same nested pattern `budget.rs`
  prices for configuration) in place of `NESTING` (192 bytes) for every
  frame, since a frame's route is known only once decoding begins. With the
  facts' 2,304 bytes this stays inside the 4 KiB decoding row.
- The latch is a few bytes in the fixed row.
- The drain charges each frame as the consumer does, one at a time, and
  releases it before the next.

The counting-allocator test (`tests/memory/step3.rs`) adds:
- deeply nested `turn.items` (depth 127 and 128, inside and around items),
  in normal processing and in the drain;
- `turn.items` with a plan followed by a command, `items: null`, a
  non-array `items`, an omitted `items`, a non-object entry, and escaped or over-long types and tool names;
- the drain on a caller's output failure (`OutputClosed`) with a boundary
  frame queued behind harmless ones, and as Codex's input ends
  (`InputEnded`);
- each strict-policy close, with nothing written for a refused request;
- `close_with_cause` before and after `close()`.

The unit tests (`src/drain_tests.rs`) add the drain at `OutputFull` on the
consumer's own write; on every caller path; a full 256-slot channel drained
past Tokio's budget of 128 (a boundary frame at the 256th place is still
classified); the stop at a head slot not yet published (`Poll::Pending`),
driven deterministically through a source given a limit of 5 whose third
poll is `Pending`, so the ready prefix is classified and the boundary frame
queued behind it is never read; `close_step` and `finished()` returning
while a concurrent sender holds a `reserve_owned()` permit; a boundary frame racing a caller's
output fault on two threads (either order latches `Boundary`); a second reply
to one RPC id, after an `interrupt` or a failed `initialized`, faulting; a
burst of calls over `pending_calls` refused as it would be outside the drain;
and an over-budget frame ending the drain while an earlier strict cause of
equal rank stays latched.

**What stays with the application.** The domain tool catalog, what its
arguments mean, authorization and outcomes; OS sandboxing (Seatbelt);
outbound model relays; credentials; and its own wording, including any
checked or unchecked installation badge it shows. `probe`, `Anchor` and
`TerminationCause` are not specific to Codex, so a contained session on
another harness can use them when one is designed.
