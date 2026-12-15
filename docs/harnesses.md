# Running a Library workflow with a harness

Each harness is the person's managed install in the shared folder
([Managed harnesses](#managed-harnesses-v040)), installed from first use or
the harnesses view. For the checks below, a Rust host can instead name an
installed executable with that harness's `HarnessConfig::path_override` in
`HarnessesConfig::each`. Use the same engine revision for the Cargo
dependency and `@chirality/engine-ui`. The standard layout supplies the
harness picker when more than one is ready. Apps that copied
`permissions/engine.toml` into a custom ACL must refresh that copy.

Choose **Sign in** beside an installed Claude Code or Antigravity on first
use, or open **Harnesses** in the navigator to sign in again. Finish in the
supplier's browser page. An existing supplier profile can be used directly.
Only the person performs this live check. Start a turn, reopen the app and
send another turn on the same thread to verify the supplier kept the login.

Claude Code runs its own `auth login` command with its output discarded.
Antigravity runs `agy acp` on a separate connection. After initialization the
engine asks for the advertised `oauth-personal` browser method with
`authenticate`. It never launches a terminal method or asks for a code or key.
Both use the verified installation without opening a project or attaching
tools. The supplier owns the browser callback and stores the login.
[Google’s ACP guide](https://antigravity.google/docs/ide/extensions/acp/) · [Antigravity terms](https://antigravity.google/terms/)

Chirality uses Claude Code’s streaming CLI for turns. The product runs the binary under
Anthropic’s Commercial Terms. The end user’s own account or provider is
billed directly. [Claude Code product terms](https://code.claude.com/docs/en/legal-and-compliance#can-customers-offer-claude-code-in-their-products) · [Programmatic CLI](https://code.claude.com/docs/en/headless)

Rust hosts that exhaustively match the engine's request or answer enums should
handle the native choice and form variants when adopting this revision. Hosts
that construct snapshots or thread summaries by literal give each thread its
`harness` and each harness its `account` and `models`. For a snapshot with no
waiting messages, set `queued` to `None`. Exhaustive event matches also
handle `Queued` and `Dequeued`. Account and action matches need
`Account::BrowserSignIn` and `HarnessAction::SignOut` respectively.

## Application tools

Set `EngineConfig::tools` to the application's `AppTools`: `0..N`
namespaces, each with its tools, answered by one handler. The engine's own
namespace (`chirality`) is refused before any supplier starts. The ordinary
`plugin` and `chirality_engine::new` constructors offer that catalog to every
harness alongside its native tools, as one MCP server per namespace under one
loopback endpoint's bearer.

On opening or resuming a native session, the engine supplies a fresh endpoint
via stdio. Every call on it is the session's thread's, made in its running
turn. Antigravity 1.5.22 can retain registration details in its private
session database. Close revokes the endpoint; the old header grants no
authority to a reopened session.

Each Codex app-server process has an endpoint of its own, admitting each
thread's calls under that thread's running turn; a restarted Codex gets a new
one. The engine names it in `config.mcp_servers` (`url` and `http_headers`)
on each `thread/start`, `thread/resume` and `thread/fork`, in the request
alone: nothing is written to the Codex home. Codex 0.174.0 names the calling
thread in `_meta.threadId`, a subagent's own included; a subagent has its
parent's MCP servers. Every call reaches the handler with its thread, turn and
project; a call from a thread in none of the engine's projects is refused.

On a Claude Code session, sending a user message leaves its tool calls
disabled until the supplier reports `command_lifecycle` with `started`
for that command and session. An `init` naming the message can identify
its result but grants no tools. When Claude Code starts a turn of its own,
its `init` names the session and no user message. That turn has its own
lease until its result arrives, even if the thread view is catching up.
Stop withdraws active and pending access. Any supplier turn that begins
between Stop and Engine's next command runs without tools.
A session-bound call identifies the thread and its active turn.
It cannot identify which instruction led to a call or
distinguish an unnamed background subagent from its parent.

The harness asks for approval, and the person answers. An `AppTool` whose
`approval` is `ToolApproval::PreApproved` runs with no prompt where the
harness offers a per-tool setting, which `HarnessCapabilities::tool_pre_approval`
declares: Codex takes `tools.<name>.approval_mode = "approve"` in the tool's
server, and Claude Code takes the tool in `--allowedTools`
(`mcp__<namespace>__<tool>`). Antigravity 1.5.22 takes per-tool rules only
from its saved `settings.json` (`mcp(server/tool)`), which the engine does not
write, and `agy acp` takes no session settings, so it declares none. Any other
tool is the harness's to ask for. Codex, under `approvalPolicy="on-request"`
(Ask and Read only access), asks with `mcpServer/elicitation/request`. Its
approval of an MCP tool call reaches the person as a choice of the answers it
offers: allow, allow for this session or always (as its `_meta.persist`
offers them), or decline. A web page it asks the person to open reaches them
as its address, which they open or decline. Any other form (text, choices, yes
or no, numbers within their bounds) reaches them with the defaults it proposes.
Each answer goes back unaltered, and Cancel declines and stops the turn. Under Full access
(`approvalPolicy="never"` with `dangerFullAccess`) Codex 0.174.0 runs the
tool with no prompt, by its own policy.
Codex keeps no history item for an MCP call that Stop cut off.

A host can request Claude Code's restricted tool launch by setting `tools` to
`ToolPolicy::ApplicationCatalog` in Claude Code's `HarnessConfig`
([Launch configuration](#launch-configuration)). That policy requires an
application catalog. The adapter waits for Claude to
confirm the server's dynamic registration and tool names. Administrative
policy can refuse the configuration. The effective tools a model sees depend
on its runtime; scripted qualification inspects that model request.

For Antigravity, its `HarnessConfig::agent` selects an existing named agent
in the host-controlled project. The caller supplies its definition in
`.agents/agents/<name>.md`. An eager MCP tool declaration can expose a domain
operation directly; the ordinary lazy gateway can also dispatch it. A named
agent is a launch selection. Its effective tools and resource access depend
on the runtime and can change on native resume. A host requiring a fresh
restricted session should always create one. Antigravity 1.5.13 omits the
result from some completed native tool items even when the model has already
received it.

A host that launches the supplier itself can use `chirality_engine::mcp::Bridge`.
Start it `SessionBound` for a supplier session serving one thread, or
`SharedProcess` for a process whose calls name their thread in
`_meta.threadId`. Give the endpoint only to that supplier. Hold the lease
returned by `begin(thread, turn, project)` for that thread's active turn,
revoke it on Stop, and call `close` at shutdown. `Limits::encoding_reservation`
states the most the endpoint's encoding holds. A call's arguments reach the
handler as the text the supplier sent (`ToolCall::arguments`), duplicate keys
and all, never parsed on the way; `ToolCall::arguments_json` parses them. Use
`start_raw` for limits of the host's own. The callback's MCP item ID identifies
the engine invocation. Claude Code can attach a vendor tool-use ID; the
bridge assigns the callback ID independently of that metadata. The host
retains authority over domain effects, including an operation that continues
after the supplier stops waiting for its result.

### The application's own MCP servers

Set `EngineConfig::external` to the application's own stateless Streamable
HTTP MCP servers. Each `ExternalServer` names a `namespace` (one of the
session's namespaces beside `AppTools`', never `chirality` and never given
twice), its `url`, and `auth`: the callback that issues its header for a
session, or `None` for a server that takes no header. The engine refuses
(`Invalid`) a configuration no session can take, and any external server
beside a harness launched with `ToolPolicy::ApplicationCatalog`. Contained
sessions take none.

The supplier connects to the server directly. The engine runs no proxy,
listener or forwarder for it, and its calls are not admitted under the
engine's `TurnLease`: the application enforces turn admission, attribution
and revocation itself, with the header its callback issued for the session.

`auth` is asked once for each session an authenticated server is wired to,
with an `ExternalSession` naming the server, harness, project and thread. Its
header goes to that session's supplier alone, as the engine's own bearer does,
and never to a file, log or engine state.

| Harness | Where the header goes | The session's `thread` |
| --- | --- | --- |
| Codex | `config.mcp_servers.<namespace>.http_headers` of that `thread/start`, `thread/resume` or `thread/fork` | the thread resumed; none for a start or fork, whose thread Codex names only in its answer (a fork's `forked_from` is the thread forked). Each call names its thread in `_meta.threadId` |
| Claude Code | `mcpServers.<namespace>.headers` of `initialize`, on standard input | the session's thread, new or reopened |
| Antigravity | refused | none asked |

`HarnessCapabilities::external_mcp_auth` declares whether a harness can take
the header. Antigravity 1.5.22 keeps a session's MCP servers, headers
included, in its live-session database
(`~/.gemini/antigravity-cli/conversations/<session>.db` and its `-wal`,
`0o600`), so it declares `false`: a session with an authenticated server is
refused with `EngineError::ExternalAuthUnsupported` before the callback is
asked or Antigravity starts, and a server that takes no header is given to it
in `session/new` and `session/load`. Codex 0.174.0 and Claude Code 2.1.337
write no header to their home, profile, project or temporary folder, and
declare `true`.

Codex keeps a loaded thread's MCP connections until it unloads the thread.
At 0.174.0, a `thread/resume` of a thread its app-server still has loaded
takes neither a fresh header nor another server: the server goes on hearing
the header the thread was loaded with. The engine resumes only a thread its
Codex has not loaded, so each resume connects with its own header; while a
thread stays loaded, its calls carry the header of the start, resume or fork
that loaded it, until the thread unloads or Codex restarts (the owner's
decision, `G2-11`).

To run the stub-server checks against the installed runtimes:

```sh
CHIRALITY_TEST_CODEX=/absolute/path/to/codex \
CHIRALITY_TEST_CLAUDE=/absolute/path/to/claude \
CHIRALITY_TEST_AGY=/absolute/path/to/agy \
cargo test --locked -p chirality-engine external -- --nocapture
```

## Exercise the installed runtime without an account

```sh
CHIRALITY_TEST_AGY=/absolute/path/to/agy \
CHIRALITY_TEST_LIBRARY=/absolute/path/to/library-v3.6.0/workflows \
cargo test --locked -p chirality-engine live_antigravity_workflow -- --nocapture
```

The test creates a scratch profile and runs the real CLI against a loopback
Gemini model. It selects a Library workflow, changes the model, approves a
real shell tool call, answers a question, interrupts a running turn, and
reopens the engine and continues the same native conversation. Its second
process verifies that prior messages reach the model. On macOS the test
restricts the CLI’s outbound network access to localhost.

To run the corresponding Claude Code test, use the installed executable.

```sh
CHIRALITY_TEST_CLAUDE=/absolute/path/to/claude \
CHIRALITY_TEST_LIBRARY=/absolute/path/to/library-v3.6.0/workflows \
cargo test --locked -p chirality-engine live_claude_workflow -- --nocapture
```

This runs the normal CLI against a loopback Messages API. It checks the
effective model and effort, the command’s effect in the project after
approval, a native question, Stop, and continuation after the engine restarts.
A separate empty-profile run checks the signed-out error.

## The conformance suite

The scenarios in `crates/engine/fixtures/conformance/scenarios`, one per file,
run unchanged on every harness through the public API. Each pull request
replays them over the frames recorded from each harness's Tested Version
(`conformance_replays`); a new scenario file is run by the same test and
needs its recordings. To run every scenario live and keep its frames:

```sh
CHIRALITY_TEST_CODEX=/absolute/path/to/codex \
CHIRALITY_TEST_CLAUDE=/absolute/path/to/claude \
CHIRALITY_TEST_AGY=/absolute/path/to/agy \
CHIRALITY_CONFORMANCE_RECORD=1 \
cargo test --locked -p chirality-engine live_conformance -- --nocapture
```

Each run uses a scratch profile and a loopback stub model, and checks that
the engine opened none of the credential files planted in that profile and
wrote none of their values. `CHIRALITY_EXPORT=1 cargo test -p chirality-engine
interface_data` then writes the interface's replay data from the recordings.

## Verify a live installation

Repeat steps 1–5 with **Antigravity**, then **Claude Code**. For the Claude
approval check, create `.claude/settings.local.json` in the empty test
project with the following permission rule before opening the project. The
official CLI will ask for a Bash call even if it would ordinarily run that
command automatically.

```json
{ "permissions": { "ask": ["Bash"] } }
```


1. Add an empty project folder. Start a new thread and choose the harness.
   Select a model from its picker and a Library workflow such as **define-work**.
2. Send `Use the selected workflow. Call the project Orchard. First, give me one sentence about its purpose.`
   Watch the text arrive. The conversation should show the workflow on the sent message.
3. In a permission mode that asks about shell commands, send
   `Use your shell tool to run printf orchard-approval and tell me its output.`
   When the runtime asks, choose the one-time approval. Look for the command
   output and for the agent to finish the same turn. If the command runs
   without asking under the current settings, that run verifies execution only.
4. Send `Write a detailed twenty-paragraph project brief.` Press **Stop** while
   the response is streaming. The running indicator should clear and the
   composer should accept a new message.
5. Start another draft and change its harness. Quit and reopen the app. Select
   the original conversation and send `What project name did we choose?` The
   thread should still show its original harness and answer **Orchard** using
   the earlier turn.
6. Open a Codex conversation created before adopting the new revision. Send a
   follow-up and check its old turns and new reply. To check isolation, point
   the unused harness at a missing executable and relaunch. That harness
   shows why it cannot be used, is not offered for a new thread, and a working
   harness still completes a turn.

The engine keeps the project, harness, native session ID and display settings
needed for routing. The supplier keeps the conversation. Use the same supplier
profile and the same app state directory after relaunch.

## Managed harnesses (v0.4.0)

Designed with the owner (2026-12-03). [PRD.md](PRD.md) gives the requirements;
this is the design. A breaking change, with no deprecated forms kept.

Built: the configuration and constructors, the snapshot and `Event::Harness`,
`path_override` probes, reading the active version (its `.lock`, its
`.in-use` lease, its digest and Codex's `.verified.json`), every launch
through the `Anchor` with its lease, the supported targets, when Codex
starts, the update check, install, update, cancel, roll back, apply and
pruning, their Tauri commands, and the interface's Install and harnesses
view.

### What a host configures

```rust
pub struct EngineConfig {
    pub harnesses: HarnessesConfig,
    pub state_dir: PathBuf,
    pub workflow_roots: Vec<PathBuf>,
    pub tools: Option<AppTools>,
}
pub struct HarnessesConfig {
    pub managed_dir: Option<PathBuf>, // `None`: the shared folder below
    pub allow_managed_installs: bool, // `false`: install, update and roll back are refused; the shared active version still runs
    pub check_updates: bool,          // `false`: no update check leaves the machine
    pub each: BTreeMap<Harness, HarnessConfig>, // a harness not named takes the defaults
}
#[derive(Default)]
pub struct HarnessConfig {
    pub path_override: Option<PathBuf>, // Rust only: tests and specialized hosts
    pub home: Option<PathBuf>,          // the supplier's own home; `None`: the person's own
    pub settings: Vec<String>,          // passed to the supplier as it starts, in its own form
    pub tools: ToolPolicy,              // `Standard`, or `ApplicationCatalog` only
    pub agent: Option<String>,          // an agent definition of the supplier's, by name
}

// crates/engine
pub fn new(config: EngineConfig) -> Result<Engine>;
pub async fn start(config: EngineConfig) -> Result<Engine>;
// crates/tauri
pub fn plugin<R, F>(config: F) -> TauriPlugin<R>;
```

The default is the shared folder, installs allowed, update checks on and
every harness at its defaults.

#### Launch configuration

`home`, `settings`, `tools` and `agent` are the host's launch configuration,
meaning the same for every harness. Which of them a harness carries out is its
adapter's, checked when the engine is made: the engine refuses to be made
(`Invalid`) when a harness is given one its adapter does not carry out. The
contained session contract (`IF-14`, `DEL-06-01` and `DEL-06-02`) takes
`tools` and `agent` up for contained mode on every harness.

| Setting | Codex | Claude Code | Antigravity |
| --- | --- | --- | --- |
| `path_override` | yes | yes | yes |
| `home` | `CODEX_HOME` | refused | refused |
| `settings` | each a `-c key=value` of `codex app-server`, after the engine's subagent limits | refused | refused |
| `tools: ApplicationCatalog` | refused | restricted launch (`--restricted --tools "" --strict-mcp-config`) | refused |
| `agent` | refused | refused | `.agents/agents/<name>.md` in the project |

#### One API for every harness

Every harness is reached through the same operations: `start_thread` names
the harness, and `send`, `harness_options`, `sign_in`, `cancel_sign_in` and
`sign_out` take the thread or harness they act on. `sign_in` and `cancel_sign_in`
require `HarnessAction::SignIn`. Only Codex declares `SignOut`, needed by
`sign_out`. Undeclared actions return `Unsupported` before reaching the adapter.

Codex gives the host a URL in `Account::SigningIn`. For Claude Code and
Antigravity, `sign_in` waits while the account shows `BrowserSignIn`. A
successful supplier response sets `SignedIn` without email or plan. Each
harness allows one attempt at a time. Cancel, failure or a five-minute
timeout ends the process and returns the account to `Unknown`. The engine
starts with `Unknown` again on relaunch and leaves the supplier’s profile
alone. After success the next use of an idle session reopens it with the
supplier. A running turn or pending Claude Code work keeps its process.
No message is retried automatically.

A thread's settings are one
`TurnSettings` on every harness: its `Access` and the supplier's own
selections by the ids `harness_options` gives (Codex's `model` and `effort`).
Each harness's account and models are on its `HarnessState`, and change with
`Event::Harness`. `Access` orders `ReadOnly`, `Ask` and `FullAccess`, and says
`Unknown` where the engine does not know a supplier's level; `within` and
`at_most` compare a level with a ceiling, treating an unknown one
conservatively. Codex runs an unknown level read only. Claude Code and
Antigravity take the access with a thread's start and send, run at the level
their own selections set, and report it as unknown.

#### Starting a turn only when idle

Use `Engine::try_start_turn(project, thread, message, settings)` on an
existing standard conversation when the host needs to retain an unsent
message. Ordinary `send` still steers or queues according to the adapter.
The conditional operation checks the selected project and thread together.
A snapshot alone cannot rule out a start in flight, an earlier peer
delivery or work the supplier has begun.

| `TurnAdmission` | What the host can rely on |
| --- | --- |
| `Accepted { turn }` | The adapter admitted a new Engine turn for the selected conversation. Follow its events for completion or failure. |
| `NotIdle` | The thread was ineligible, for example because of a running turn, a pending question, unfinished background work or an earlier delivery. |
| `NeedsPreparation` | The session needs opening or its current choices do not meet the request. Prepare it separately before a fresh attempt. |

Both refusals leave the message with the host. Engine sends no prompt or
steer, schedules no later delivery and applies none of the request's
settings. The host can discard the message or decide to try again.

Read `HarnessCapabilities::session_settings` (`sessionSettings` on the
client). When true, use `harness_options` with the existing thread to open
the session and select any changes. Claude Code and Antigravity compare
each specified value with the prepared session. Omitted choices retain
their current values, except that Claude Code Full access requires explicit
selection and confirmation and must be requested again. A refusal leaves
the prepared session as it was. With turn-local choices, Codex can resume
the thread and applies the settings to the new turn. Engine publishes those
choices only after Codex confirms the turn. An unconfirmed choice cannot
raise the thread's assignment ceiling. If it makes the previous level
uncertain, Engine limits assignments to read-only until the level is known.

An invalid destination or an unsupported input fails before prompt
dispatch. An error after submission can mean the reply was lost. Inspect
the conversation and the application's own outcome before considering a
repeat. Engine does not retry a conditional message. A native prompt
write can still fail after admission. That turn reports failure.

Keep the Engine instance, project and thread with the returned ID. Codex
supplies its turn ID. Engine names native turns locally, and history can
give them different names after reopening. A later ordinary message can
join a turn. A leased call can precede the reply. A host that needs the
match can withhold the call and check a fresh one once it knows the ID.
The host still has to verify the caller, intended work and current
authority. An accepted turn proves neither the cause of a call nor the
outcome of an operation. Stop withdraws calls while admitted application
work remains with its owner.

Desktop hosts adopt the Rust crates and interface package at the same
revision, update their copy of [the generated permission
file](../crates/tauri/permissions/engine.toml) and grant `allow-engine` to
the intended windows. The typed client exposes `tryStartTurn` through
`engine:try_start_turn`. Client implementations must provide the method
and the new capability field. Ordinary composers can continue using
`send`.

#### File changes in a conversation

A `fileChange` item preserves the proposed diff. In Codex events and
history, `status` carries the supplier's report (`running`, `completed`,
`failed` or `declined`). An absent or unrecognized status leaves the
outcome unknown. `done` alone cannot establish application. A declined
patch can be a finished item in a completed turn.

Each `FileDiff` keeps the supplier's original `diff` text. `operation`
distinguishes added and deleted file contents from an update. Update
text can include unified diff hunks and a note about a move. The move
destination also has its own field (`move_to` in Rust, `moveTo` in
TypeScript). The same text can describe an edit or be
the contents of a new file. Keep unclassified supplier text literal when
the operation is absent.

The UI's `completedFileDiffs(item)` and `changesOf(view)` count only
finished patches reported completed. Inspect the file in the owning
workspace to establish its current contents. An approval response
establishes what the person chose, and a supplier report establishes
what the supplier said happened.

#### Fork and subagents

`HarnessAction::Fork` is declared where the supplier forks a conversation
at a message: Codex (`thread/fork`) and Claude Code. A Claude Code fork
through a turn that has ended launches `--resume <thread's session>
--fork-session --resume-session-at <the turn's last message> --session-id
<fork's session>`, and leaves the thread forked as it was. Claude Code keeps
the fork only once it is sent a message. Until then the routing index keeps
where it was forked (`ForkPoint`: the thread and the message's id, nothing
said), cleared as Claude Code makes the fork; after a restart a fork not yet
made reads its source's conversation through that message. Antigravity `1.5.22`'s ACP offers no fork.

What each supplier sends about its own subagents at its Tested Version, and
what the engine shows:

| Harness | The supplier sends | The engine shows |
| --- | --- | --- |
| Codex | Each subagent as a thread of its own | The subagent's thread under its parent, read, followed and stopped like any thread |
| Claude Code | The `Agent` tool call, `system/task_*` frames naming the task and that tool call, and the subagent's own messages marked with `parent_tool_use_id`; its own conversation in `<session>/subagents/agent-<id>.jsonl`. `stop_task` stops one running subagent, and the parent's turn goes on | One `ItemBody::NativeSubagent` in place of the `Agent` call: its task, status, what it has sent so far (the newest within `NATIVE_SUBAGENT_ITEMS` and `NATIVE_SUBAGENT_BYTES`) and its result, changed as each frame arrives and read again from history. `Engine::stop_subagent` stops it (`HarnessAction::StopSubagent`) |
| Antigravity | `invoke_subagent` as one tool call, completed when the subagent starts. The subagent's tool calls and their approvals arrive on the parent's session, its text does not. ACP has no request to stop a subagent: `session/cancel` ends the parent's turn and the subagent with it. `session/load` of the subagent's conversation, the prefix of its tool calls' ids, gives its tool calls | That tool call, and the subagent's tool calls and approvals as the parent session's |

At `2.1.337` Claude Code runs a subagent in the background unless the model
asks otherwise. The parent's turn can then end while the subagent works: the
subagent's item goes on changing in that turn, still running, and a request
it makes reaches the person as any other and stays theirs to answer until
Claude Code withdraws it. A request asked once a thread's last turn has
ended holds no turn: a message sent meanwhile starts its own. When the
subagent finishes, Claude Code starts a turn of its own, shown as a turn with
no message from the person (`StreamEvent::SupplierTurnStarted`), which a
message sent meanwhile waits behind; one Claude Code begins as the engine's
message begins is a turn of its own beside the engine's, ending as it says
before the engine's turn, which Claude Code runs after it. A request Claude
Code withdraws before the engine has taken it in is never asked. A foreground subagent's last
message comes only as its result.

#### Access ceiling

`HarnessAdapter::access_ceiling` gives an assigner's access. On Codex it is
that of the last turn the engine started (read only before one). On Claude
Code it is the mode its supplier last reported on the thread's open session:
`Unknown` before it has reported one, including when its `initialize` names
none, and once that session has gone or its supplier has ended. Otherwise it
is `Unknown`.

For a Claude Code assignment at Full access, `assignment_ceiling` binds the
grant to the current session, thread, project and turn. The person must select
`bypassPermissions` in a standard session. Claude Code must confirm the
selection and report it on the command that started the turn. A message from
another thread, a report, a fork or a restored setting cannot select it.
An assigned Claude Code worker never starts in that mode.

`HarnessAdapter::open_assigned` opens an assigned thread at a level of its
own harness that stays within that ceiling, keeping a selected level that
does, and otherwise taking the most that does. Where none does it returns
`EngineError::AccessCeiling` and starts no supplier. The thread's first turn
runs only once its supplier reports a level within the ceiling, and never
on a Claude Code mode it has not reported. A Codex thread reported above the
ceiling is unsubscribed and never taken in; one reported lower than asked
runs its first turn at that lower level. Each adapter maps its harness's
levels at its Tested Version:

| Harness | Level | Access |
| --- | --- | --- |
| Codex `0.174.0` | sandbox `readOnly`, the person asked for more (`untrusted`, `on-request`) | `ReadOnly` |
| | `workspaceWrite`, the person asked for more | `Ask` |
| | `dangerFullAccess` with `never` | `FullAccess` |
| | anything else: `never` with a narrower sandbox (it runs an unapproved tool call unasked), another policy with `dangerFullAccess`, a granular policy, a reviewer other than the person, network access, another writable root, `externalSandbox` | `Unknown` |
| Claude Code `2.1.337` | `manual` (reported as `default`), `plan`, `dontAsk` | `ReadOnly` |
| | `acceptEdits` | `Ask` |
| | `bypassPermissions` | `FullAccess` |
| | `auto` (a classifier may grant what is asked) | `Unknown` |
| Antigravity `1.5.22` | `default`, `accept-edits`, `plan` | `Unknown` |

Antigravity's modes ask "per your permission settings": the person's saved
preset, which `agy acp` takes no session setting for and does not report.
Two sessions reporting `default` can differ on whether a workspace read
requires approval. No Antigravity mode is known to stay within a ceiling
below full access.
An assigned thread starts at:

| Ceiling | Codex | Claude Code | Antigravity |
| --- | --- | --- | --- |
| `ReadOnly`, `Unknown` | `read-only`, `on-request` | `default` | refused |
| `Ask` | `workspace-write` writing neither `/tmp` nor `$TMPDIR`, `on-request` | `acceptEdits` | refused |
| `FullAccess` | `danger-full-access`, `never` | `acceptEdits` | `default` |

Codex (its `execpolicy` rules) and Claude Code (its `permissions.allow`)
honor the person's own saved allow rules at every level, as Antigravity
does its per-tool rules. They are the person's answers given ahead, and the
engine does not override them (PRD §7). At Claude Code `2.1.337` a saved
allow rule runs a command unasked in `plan` too. A higher level is reached
only through the harness's own request to the person.

A harness with a `path_override` is not managed. The engine probes it at
start and when it is launched, and refuses to install, update or roll it
back. Each launch opens the executable once and launches that same anchor:
when its digest differs from the one last probed, its version is probed again
on that anchor, and the minimum enforced, before anything runs. Bytes probed
before say nothing of the file now named: every check first requires that
this process may run that file, and is `Failed` otherwise. On Unix that is
its execute permission. On Windows the file is opened for reading its data
and attributes and for execution (access mask `0x00A1`), following a link
as on Unix, and the final path it resolves to must end in `.exe`, as the
launch requires. A managed release reached through a link is still refused
before this, when it is checked for reuse. A launch that
finds a harness unusable publishes its `install` as it found it. A call that
would open an Antigravity or Claude Code session the snapshot shows unusable
checks it again first, so an executable put right is used without a restart. A probe that fails (missing, not a regular file, unreadable, or no
version) is `InstallState::Failed`; a version below the minimum is
`Incompatible`. Tests set it from `CHIRALITY_TEST_CODEX`,
`CHIRALITY_TEST_AGY` and `CHIRALITY_TEST_CLAUDE`.

### What the snapshot shows

The usable installation and an install or update in flight are separate, so
an update never hides a working version, and a failed or cancelled update
leaves it as it was.

```rust
pub struct Snapshot {
    pub harnesses: Vec<HarnessState>, // all three, in `Harness` order
    pub queued: Option<Vec<QueuedMessage>>,
    // ...
}
pub enum Event {
    Harness { state: HarnessState },
    Queued { queued: QueuedMessage },
    Dequeued { id: u64 },
    // ...
}
#[serde(rename_all = "camelCase")]
pub struct HarnessState {
    pub harness: Harness,
    pub managed: bool,                        // allow_managed_installs && no path_override && a supported target
    pub install: InstallState,                // the usable installation only
    pub operation: Option<HarnessOperation>,  // an install or update in flight, or the last one's failure
    pub runtime: HarnessRuntime,
    pub running_version: Option<String>,      // Codex: the version its app-server runs; `None` otherwise
    pub pending_restart: bool,                // Codex: the active version differs from the running one
    pub capabilities: HarnessCapabilities,    // what its adapter declares: actions, and the supplier's settings
    pub minimum_version: String,              // the oldest release accepted (Reference versions)
    pub tested_version: String,               // the release the engine's tests are taken at
}
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum InstallState {
    Checking,     // being checked as the engine starts; a call for it waits
    NotInstalled,
    Ready { version: String, path: PathBuf, update_available: Option<String>, rollback_version: Option<String> },
    Incompatible { version: String, minimum: String, path: PathBuf,
                   update_available: Option<String>, rollback_version: Option<String> },
    Failed { message: String }, // no usable installation: a failed `path_override` probe, a corrupt active install
}
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HarnessOperation {
    Installing { bytes: u64, total: Option<u64> },
    Updating { to_version: String, bytes: u64, total: Option<u64> },
    Failed { message: String }, // a download, checksum, extraction, probe or rollback that failed
}
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HarnessRuntime {
    Idle,
    Starting,
    Running,
    Failed { message: String },
}
```

- **`capabilities`** is each adapter's declaration: only what its supplier
  offers at its Tested Version and the adapter carries out end to end. The
  core refuses any other action with `EngineError::Unsupported`, before
  anything reaches the supplier; a message that attaches files or mentions
  threads needs `attach` or `mention`. Codex declares mid-turn `steer`; on
  Claude Code and Antigravity, a message sent while a turn runs waits in
  memory and starts a turn of its own when that turn ends, in the order sent,
  marked with the thread that sent it if another thread did. What waits for a
  thread archived or removed, or sent by one, is dropped, and one still
  waiting when the engine stops is not delivered.
- **`queued`** lists the person's waiting messages across threads in send
  order. The field is absent on the wire when empty. A `Queued` event
  carries the same id, thread and message as the snapshot. Keep one entry
  per id in ascending order and remove it on `Dequeued`. A dropped message
  also leaves the queue, so only the turn's user item shows that it was sent.
  After a gap, replace the list from the fresh snapshot.
- **`managed`** says whether the interface offers Install, Update and Roll
  back for that harness. When it is `false`, a `NotInstalled` harness shows
  no Install.
- **`operation`** is `None` when nothing is in flight. Cancel sets it back to
  `None`, and `install` is unchanged. A failure stays as
  `operation: Failed` until the next install, update, rollback or
  `check_harness_updates`.
- **Messages** are the engine's own wording for what failed, never a
  supplier's page.
- **`HarnessRuntime` for Codex** is the one `app-server` process.
  `running_version` is the version it was started on, and
  `pending_restart` is set while that differs from the active version and
  the active version is `Ready` (see
  [Updating Codex](#updating-codex)).
- **`HarnessRuntime` for Antigravity and Claude Code**, which run one process
  per open thread:
  - `Idle`: no session is open, and the last start did not fail.
  - `Starting`: a session is opening and none is running.
  - `Running`: at least one session is open.
  - `Failed`: no session is open and the last start failed.

  A session that fails to start reports its error on that thread and on the
  call that opened it. It does not mark the harness `Failed` while another
  session is running. A session whose process ends on its own is no longer
  counted, so the runtime follows the processes without another call.

Codex's status (`CodexStatus`, removed) is its `HarnessState`.

### What a host or the interface calls

```rust
impl Engine {
    pub async fn check_harness_updates(&self) -> Result<()>;
    pub async fn install_harness(&self, harness: Harness) -> Result<()>;
    pub async fn update_harness(&self, harness: Harness) -> Result<()>;
    pub async fn cancel_harness_install(&self, harness: Harness) -> Result<()>;
    pub async fn rollback_harness(&self, harness: Harness) -> Result<()>;
    pub async fn apply_harness_update(&self, harness: Harness) -> Result<()>;
}
```

Each is also a Tauri command (`engine:check_harness_updates`,
`engine:install_harness`, `engine:update_harness`,
`engine:cancel_harness_install`, `engine:rollback_harness`,
`engine:apply_harness_update`). Install and update return once accepted;
progress and the result arrive as `Event::Harness`. Install, update, cancel
and roll back are `Invalid` for a harness that is not `managed`.

`check_harness_updates` reads each managed harness's `active.json` again
(so another application's promotion shows), then the channel of each one
installed, and returns once each is read. When it finds another entry
active, even at the same version (another executable or `sha256`), that is
a changed active version, as a promotion is: a start that failed is made
again. It is `Invalid` with
`check_updates` off. A successful read clears that harness's last
`operation: Failed`. A channel that cannot be read (offline, rate
limited, a server error) leaves that harness's `install` as it was and sets
no `update_available`; it never makes a `Ready` harness anything else.
Nothing is checked or downloaded until one of these is called;
`chirality_engine::new` makes no network call.

### When Codex starts

In `crates/engine` and `crates/tauri` both, making the engine never waits
for Codex, or for any harness's probe. `chirality_engine::new` must be called within a
Tokio runtime (`Invalid` otherwise); the Tauri plugin makes it in the app's.
What needs nothing run (an unsupported target, no `active.json`, a missing
`path_override`) is in the first snapshot. Each other harness is `Checking`
until its hash and version probe, in a task of its own, finishes and is
published as `Event::Harness`; a call for that harness waits for that check
only. A first check that ends after `active.json` has changed (a rollback
or a promotion while it probed) publishes nothing: what `active.json` names
then is checked instead, unless a check of it was published meanwhile.
`shutdown` stops each check still running: its version probe is
killed and reaped before `shutdown` returns, and nothing a check found is
published once shutdown has begun.
- **Codex is `NotInstalled`, `Incompatible` or `Failed`:** Codex is never
  started. Projects, every harness's threads (from the core's routing index,
  Codex's as they were recorded) and the snapshot are usable at once.
- **Codex is `Ready` and projects exist:** the engine starts `connect()` in
  the background as soon as its check finishes. Everything else is usable at once.
  Codex's runtime shows `Starting`. When it is running, the account is read
  and Codex's listing (`thread/list`) refreshes what Codex has of the threads
  the engine routes, and finds their subagents; a thread another client of
  the same Codex profile made is not taken in.
- **Codex is `Ready` and no project exists:** Codex stays `Idle` until a
  project is added, the person presses **Sign in**, or a Codex thread is
  started; each starts `connect()` first.

`FirstUse` and the harnesses view (`Harnesses`, opened from a quiet
**Harnesses** button in the navigator, marked when an update is available
or Codex has a restart pending) in `packages/ui` show each harness's
state. A `managed` harness that is not installed shows Install. An install
or update shows its progress and Cancel. Otherwise the harness shows its
version, with Update when `updateAvailable` is set and Roll back when
`rollbackVersion` is, and for Codex the running version with Apply while a
restart is pending. A failed operation shows its message beside the working
version. A managed `Incompatible` harness shows Update when
`updateAvailable` is set and Install (which repairs it) otherwise, on first
use too. Opening the harnesses view, and opening the workspace while a
managed harness is installed (once, quietly), call `check_harness_updates`.
**Sign in with ChatGPT** is enabled whenever Codex's `install` is `Ready`,
whatever its runtime. A ready Claude Code or Antigravity offers **Sign in**
or **Sign in again** on both surfaces. The person can still add a project
with an existing supplier login.

### Updating Codex

Codex's one `app-server` serves every Codex thread, so it moves to another
version only when no Codex work is running.
- **What is running.** Not every Codex turn starts through the engine: at
  the Tested Version a parent's subagents start their own turns
  (`crates/engine/fixtures/codex/subagent.ndjson`), and a worker can still
  be running after its parent's turn has completed
  (`subagent_message.ndjson`). Codex work is running while any of these
  holds:
  1. an engine request that starts or stops work (`thread/start`,
     `turn/start`, `turn/interrupt`) has been sent and not yet answered;
  2. any Codex thread in the snapshot, top-level or subagent, is `Running`
     or `Waiting` (Codex's `thread/status/changed` is `active`), or has a
     `turn/started` without its `turn/completed` (at the Tested Version, a thread's
     status is mostly idle before its turn's `turn/completed` arrives);
     a thread closed, archived, deleted, not loaded or in error has nothing
     running;
  3. a subagent item (`subAgentActivity`, `collabAgentToolCall`), including
     a parent's wait, has started and not completed;
  4. a subagent has been announced (by `thread/started`, or its parent's
     spawn item starting) and has neither completed its first turn nor closed. This
     covers the interval after the spawn item completes in which a subagent
     has not yet announced its own status or turn (at the Tested Version, its status
     is `idle` first).
- **Noticing a new version.** The engine re-reads `active.json` after its
  own install, update or rollback, on `check_harness_updates`, before it
  starts a Codex turn, and first in every restart below, `apply` included.
  Another application's promotion is noticed then, even when no turn or
  check ran in between. A `Ready` version that differs from
  `running_version` sets `pending_restart`; an incompatible or failed one
  does not. What a check found is remembered with the exact entry it read
  (version, executable and `sha256`): an entry is checked again only once
  `active.json` names a different one, and an entry not yet checked is
  checked before anything is stopped for it, whatever version an earlier
  entry's executable reported. A failed entry's executable is not probed
  again until then. When `active.json` is gone or cannot be read, and the
  last check read something else of it (an entry, or the other of these
  two), the installation is checked again, so the snapshot says
  `NotInstalled` or `Failed` and no restart stays pending. An engine that
  starts with no `active.json` remembers that it read none. A host with
  `allow_managed_installs: false` and no `path_override` still reads the
  shared folder's `active.json` and moves to the version another
  application made active; only an override reads none.
- **Restarting.** Automatic restart, `apply_harness_update(Harness::Codex)`
  and `rollback_harness(Harness::Codex)` all go through these steps:
  1. Re-read `active.json`; nothing more is done unless its entry is a
     verified `Ready` version other than the running one. When that entry's
     check ends after `active.json` names another entry (its result is not
     published), the move is decided for the newer entry instead. When the
     folder's `.lock` cannot be taken, the installation is `Failed` and
     `apply_harness_update` returns `Invalid`, stopping nothing.
  2. Prepare the exact release to launch: resolved, verified against its
     digest and file list, probed, leased and opened. Nothing is held while
     this runs, so Send and Stop wait on none of it; work running already
     is refused first, as in step 3. If preparing fails, `active.json` is
     read again: when it names another entry by then (a rollback, a
     promotion), the move is decided again from step 1 for that entry;
     otherwise the restart is abandoned and Codex keeps running. A check or
     preparation that ends after `active.json` has changed publishes
     nothing, so what it found never replaces the newer state; this holds
     for every check of an installation, the first one of a restart included.
  3. Hold admission: no new engine request of (1) is sent; one asked for
     meanwhile waits. If (1), (2), (3) or (4) holds, release admission; the
     restart waits for the last of that work to end with `pending_restart`
     set, and an explicit `apply_harness_update` returns `Invalid` and stops
     nothing.
  4. Confirm with Codex, all of it within one 10-second deadline that
     shutdown also ends: handle every notification already received, then
     `thread/read` each thread Codex has loaded in this `app-server`
     (subagents included) and require each to answer idle or not loaded.
     Then every notification received meanwhile is handled. Next,
     `active.json`, read without waiting for `.lock` and on a thread of its
     own (so neither the file nor a lock it waits on holds the deadline),
     must still name the release prepared; a rollback or promotion that
     completed while notifications were handled is seen here. When it names
     another entry, nothing is stopped and the move is decided again from
     step 1 for that entry: none when it is the running version (a
     rollback), the newer one when it is ready, and abandoned when it is
     missing or unusable. After four such changes in a row the restart
     waits for the next look. Last comes one decision that waits on
     nothing, made while no notification can be noted: the deadline has not
     passed, the move is still pending in the snapshot, Codex is still
     quiet, no new work started since the confirmation began, and every
     frame Codex sent of its own accord has been handled. In that same step
     the session stops taking frames: anything Codex sends after it is
     dropped, never handled or shown. Codex is then taken from being the
     running one. Anything else is no confirmation: a thread reported
     active or with no status, an error from Codex, the deadline passing
     (a notification whose handling waits on an unanswered request
     included), the connection closing or shutdown, or a
     `thread/status/changed` to active, `turn/started` or subagent item
     arriving meanwhile. Then the restart is abandoned: admission is
     released, `pending_restart` stays set, and an explicit
     `apply_harness_update` returns `Invalid`.
  5. Only then stop `app-server`, start the release prepared, update
     `running_version`, clear `pending_restart`, and release admission. If
     that start fails, no Codex runs; the next start (a rollback, a
     project, sign-in) starts the version then active. The restart is the
     engine's own task: a caller that stops waiting for `apply` does not
     stop it, nor the restart that follows the work when Codex reports some,
     and a connection asked for while it replaces Codex waits for it. A start
     that failed is made again once the active version changes, including a
     start that was under way when it changed and failed afterwards; a start
     under way that succeeds is kept. When a start succeeds while another
     version has become active (a rollback while it started), the restart
     then pending follows once Codex is idle.

  Steps 1 and 4 abandon the restart when `active.json` can no longer be read or
  its entry is not `Ready` at the version it names. An abandoned restart is
  not tried again, nor its entry checked again before a turn, until
  `active.json` names a different entry.
- **Codex dies.** Its replacement is started under the same lock as a
  restart: a connection asked for meanwhile, including once the running
  Codex's connection has ended but before its replacement begins, waits for
  it, until that end has been handled (a replacement runs, or none will). Only the session that died is replaced; a newer one is never touched.
  If that start fails, the next connection starts Codex again; once it
  keeps dying, a connection fails rather than answering as if Codex ran,
  until a managed Codex's `active.json` names another entry (a
  `path_override` stays stopped). Shutdown waits
  for a restart or replacement under way, including the reaping of the Codex
  it stopped.
- **`apply_harness_update(Harness::Codex)`** with nothing pending after its
  re-read does nothing.
- **A running Codex stays usable.** While a Codex runs, its controls (Stop,
  approvals, answers, sends) use it whatever `active.json` now names; only a
  new start needs the active version to be usable. The standard interface
  keeps the workspace while a harness's `runtime` is `Running`, and a
  thread on a running Codex keeps Send, Steer and Stop, whatever its
  `install` says. Once the person is signed out, the workspace stays while
  a running Codex has a turn under way or a request waiting on the person,
  with that turn's Stop and the request's answer; a new message waits for
  sign-in. A draft typed meanwhile is kept, and Stop stays in place of Steer.
- **Roll back** changes `active.json` under `.lock` whatever is running,
  since the running `app-server` keeps its lease on its own version; the
  move to the rolled-back version follows the steps above.

For Antigravity and Claude Code, `apply_harness_update` does nothing. A
running session keeps the binary it started with, and a new session uses
the active version.

### Supported targets

| Target | Codex | Claude Code | Antigravity |
| --- | --- | --- | --- |
| macOS, Apple silicon | `aarch64-apple-darwin` | `darwin-arm64` | `darwin_arm64` |
| macOS, Intel | `x86_64-apple-darwin` | `darwin-x64` | `darwin_amd64` |
| Linux, arm64 (glibc) | `aarch64-unknown-linux-musl` | `linux-arm64` | `linux_arm64` |
| Linux, x64 (glibc) | `x86_64-unknown-linux-musl` | `linux-x64` | `linux_amd64` |
| Linux, arm64 (musl) | `aarch64-unknown-linux-musl` | `linux-arm64-musl` | `linux_arm64_musl` |
| Linux, x64 (musl) | `x86_64-unknown-linux-musl` | `linux-x64-musl` | `linux_amd64_musl` |
| Windows, x64 | `x86_64-pc-windows-msvc` | `win32-x64` | `windows_amd64` |
| Windows, arm64 | `aarch64-pc-windows-msvc` | `win32-arm64` | `windows_arm64` |

Codex publishes static musl builds only, used on glibc Linux too. On any
other target, every harness has `managed: false`. A harness without a
`path_override` there is `InstallState::Failed` with the engine's message
that the platform is not supported.

### The shared folder

```text
<app-data>/Chirality/harnesses/
  <harness>/                 codex, antigravity, claude-code
    <version>/               one verified, extracted release, read-only
      .in-use                leased by every process using this version
      .verified.json         Codex: every file's derived SHA-256
    .staging-<random>/       a download in progress
      .owner                 locked by the process staging it
      release/               the release being prepared, moved to <version>/
    active.json              the active and previous versions
    .lock                    held to resolve, promote, roll back and prune
```

`<app-data>` is the platform's per-user application data folder (on macOS,
`~/Library/Application Support`). Every Chirality application of the user
shares it, so one install serves them all.

```json
{
  "active":   { "version": "0.173.0", "executable": "bin/codex", "sha256": "…" },
  "previous": { "version": "0.171.0", "executable": "bin/codex", "sha256": "…" }
}
```

`previous` has the same shape as `active`, or is `null`. `executable` is
relative to the version folder, and `sha256` is the executable's own digest,
derived from the verified download (see Install and update), not the
channel's digest of the download. `active.json` is written to a temporary file
in the same folder and renamed over the old one. Codex's `.verified.json` is
`{ "files": [{ "path": "bin/codex", "sha256": "…" }, …] }`: every regular
file of the release (the executable, its sidecars such as
`bin/codex-exec-server`, `codex-path/` and `codex-resources/`), all but
`.verified.json` and `.in-use`, each `path` relative to the version folder
with `/` between its parts, sorted by path. It is required: a managed Codex
is `Ready`, and launched, reused or rolled back to, only when the list
covers its executable (with the digest `active.json` gives), each listed
file is a regular file with its listed digest, and the version folder holds
nothing else: no other file and no link. The version folder must be a
real folder, and `active.json`, `.verified.json` and `.in-use` regular
files: none is followed through a link, and each is opened without
blocking, so a FIFO is refused at once. `active.json` is read up to 1 MiB
and `.verified.json` up to 4 MiB; staging refuses a release whose list
would be larger, and reads the list back as a launch would before
promoting it.

**Locks.** All are OS advisory file locks (`flock` on Unix, `LockFileEx` on
Windows), released by the OS when the last process holding them ends, so a
crash never leaves one held.
- **`.lock`**, exclusive, is held only briefly: to resolve the active
  version, to promote, to roll back and to prune. A download does not hold
  it. A `.lock` that cannot be opened or locked (not a file, no permission)
  makes the installation `Failed`, whatever `active.json` says.
- **`.staging-<random>/.owner`**, exclusive, is held by the process staging
  that folder until it promotes or abandons it. Whoever takes `.lock`
  removes each staging folder whose `.owner` it can lock without waiting
  (left by a crash). `.owner` is opened without following a link or waiting
  on a FIFO; a staging folder whose `.owner` is not a regular file, and one
  in progress, are left alone.
- **`<version>/.in-use`**, shared, is the lease. A process takes it when it
  resolves the version to launch, under `.lock`, and holds it from opening
  the `Anchor` until the child it launched has exited and been reaped. The
  engine holds one for Codex's `app-server` and one for each native session.
  The child holds it too, the version probe's included:
  `Anchor::spawn` (`SpawnSpec::lease`) gives the child its own copy of the
  locked `.in-use` descriptor: without `CLOEXEC` in that child on Unix,
  where a `flock` lock belongs to the open file and stays held while any
  copy of the descriptor is open; on Windows (the handle opened with
  `FILE_SHARE_READ` only) the child is created suspended, the handle is
  duplicated into it alone, and the child is resumed only then, so it runs
  nothing without the lease. If the application crashes, the OS
  keeps the lease until the child has exited too. The child's stdin ends
  with its parent, so the supplier process exits promptly, and pruning
  waits for it. On Windows, pruning deletes `.in-use` before anything else
  in the version, and that delete fails while any process still has the
  file open, which pruning treats as in use.
  A supplier runtime that closes descriptors it did not expect on startup
  drops its copy. Then the lease is held by the parent alone, and a crash
  releases it while the child is still exiting on its stdin's end. A test
  crashes a parent whose child keeps the inherited descriptor open, and
  shows that a prune skips the version until the child exits.

**Pruning** removes versions other than `active` and `previous`: folders
whose name is a release version (`0.171.0`: three ASCII-decimal numbers,
no sign, no leading zero); anything else in the harness folder is left alone. It runs under `.lock` after a promotion and when the
engine starts (after each harness's first check, and for a harness folder
that has no `active.json`, which a crashed first install leaves, every
version no process leases). It takes
`<version>/.in-use` exclusively without waiting; a version still leased by
any process is skipped and tried again next time. Pruning is best effort: an
error (a file still open on Windows, say) leaves that version for later and
never fails the promotion. So a version another application is still running
stays on disk until that application's process has exited.

### Install and update

1. Read the channel for the running platform's target (below). A release
   below the harness's Minimum Version is refused here, before anything is
   downloaded; `install` is unchanged.
2. Under `.lock`, held only for this, create `.staging-<random>/`, private
   to the user (`0700` on Unix), and lock its `.owner`, so no cleaner sees
   it unowned. Then download into it, reporting bytes in `operation`.
3. Check the downloaded file against the digest its channel publishes: the
   Codex tarball's SHA-256, the Claude Code binary's SHA-256, Antigravity's
   `.tar.gz` or `.exe` SHA-512. A mismatch fails and removes the staging
   folder. This digest describes the download only; it is never compared
   with an extracted executable.
4. Extract (below) or copy from those verified bytes into the staging
   folder's empty `release/`, and compute the SHA-256 of the executable as
   it is written: the **derived executable digest**. For Codex, also write
   `release/.verified.json`, listing the relative path and SHA-256 of every
   regular file of the release. Create the empty `.in-use`. Make the release read-only before it is promoted:
   folders and executables `0555`, other files `0444` on Unix, the
   read-only attribute on Windows (a lock needs only read access). Ordinary
   writes to a promoted version then fail unless the mode is changed first;
   pruning and replacement restore write permission before removing. Then
   open the executable with
   `Anchor::open(staged_executable, Some(&derived_executable_digest))`
   (`docs/embedding.md`, Verified launch), so nothing in it runs until it matches,
   and probe its version through that `Anchor`, with the staged `.in-use`
   leased. A version other than the channel's fails the update; `install`
   is unchanged.
5. Under `.lock`, re-read `active.json` and move `release/` into
   `<version>/` (see below). If the re-read `active` is already this
   version, `previous` is kept unchanged, never replaced by `active`:
   `active.json` is left as it is when that `<version>/` was reused intact,
   and otherwise only `active` is rewritten. Otherwise `active.json` is
   replaced, the old `active` becoming `previous`. Either way `active.sha256`
   is the derived executable digest. Prune.

`previous` is always `null` or a version other than `active`'s. So two
applications that both promote v2 from v1 leave `active = v2`,
`previous = v1`, whichever commits second, and v1 is not pruned. A test runs
those two promotions and one rollback, which restores v1.

**If `<version>/` already exists** (update, roll back, update again; or a
crash after a rename), under `.lock`, it is compared with the staged release:
- it is a real folder, not a link, its `.in-use` and executable are regular
  files reached through no link, its executable can be run by this process
  (on Unix, its execute permission; on Windows, opening it for reading,
  its attributes and execution, and its final path naming an `.exe`, the
  only file the Windows launch runs)
  and has the staged release's
  derived executable digest, and,
  for Codex, every file its own `.verified.json` lists is present with the
  digest listed there and that list matches the staged one: it is reused,
  and the staging folder removed;
- otherwise, if its `.in-use` can be locked exclusively without waiting: it
  is removed and replaced by the staged release;
- otherwise (in use): the update fails, and nothing in that folder changes.

**A crash between moving a release and writing `active.json`** leaves
`active.json` naming the version before, which stays usable. The new folder
is either reused by the next update to it, after it is compared with the
staged release as above, or pruned.

**Cancel** stops at any step before 5, removes the staging folder, and sets
`operation` to `None`: while downloading, extracting or hashing, while
waiting for `.lock`, and once more under it before anything changes. Shutdown
cancels an install in flight the same way.
Progress is published at most every 200 ms.

**Roll back**, under `.lock`, re-reads `active.json` and checks `previous`.
A `previous` below the harness's Minimum Version is refused with
`active.json` left as it was, `previous` included, since another
application may still accept it. Otherwise it checks that
its executable exists, is a regular file, has the recorded `sha256`, for
Codex every file in its `.verified.json` matches, and it passes the probe.
It then swaps `active` and `previous`. If `previous` is
missing or fails a check, `active` is left as it was, `previous` is cleared
(so `rollback_version` is `None`), and the rollback fails with
`operation: Failed`. Shutdown during its probe ends the rollback with
`active.json` left as it was, `previous` included. A rollback holds the
harness as an install does until its result is published: an install or
update asked for meanwhile is refused, and Cancel does not stop it.

**Every launch** resolves the active version under `.lock`, takes its lease,
opens it with `Anchor::open` and the recorded `sha256`, and spawns through
that `Anchor`, so what was verified and shown is what runs. An active
executable that no longer matches its digest is `InstallState::Failed`.

A promotion leaves running work alone: an Antigravity or Claude Code process
keeps the binary it started with, and Codex follows
[Updating Codex](#updating-codex).

### Release channels

Observed 2026-12-03. Only unmodified official releases are installed.
Channels and downloads are read over HTTPS only, redirects included: rustls
(ring) with the platform's certificate verifier on macOS and Linux, SChannel
on Windows. Tests point the channels at a loopback server.

| Harness | Channel | Asset | Verified by |
| --- | --- | --- | --- |
| Codex (OpenAI) | `https://api.github.com/repos/openai/codex/releases/latest`, `rust-v*` tags | `codex-package-<target>.tar.gz` (`bin/codex`, or `bin/codex.exe` on Windows, and `codex-path/`) | The asset's SHA-256 `digest`, then the version and `initialize` handshake |
| Claude Code (Anthropic) | `https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases/stable`, then `latest` only if stable is below the minimum, then `<version>/manifest.json` | `<version>/<platform>/<binary>`, `<binary>` from `platforms.<platform>.binary` | `platforms.<platform>.checksum` (SHA-256), then `--version` |
| Antigravity (`agy`, Google) | `https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/<platform>.json` | `url` from `{ version, url, sha512 }` | `sha512`, then `--version` and the ACP handshake |

- **Codex** is read from GitHub's API without authentication, which allows
  60 requests an hour from one address. A rate-limited, offline or failed
  read is a failed check only (see `check_harness_updates`). Codex also
  publishes `.tar.zst` and, for Linux, sigstore bundles. Latest on
  2026-12-03: `rust-v0.173.0`.
- **Claude Code** uses `stable` for installs and update checks. Only when
  `stable` names a valid release below the engine's Minimum Version does the
  engine read `latest` from the same bucket. The same minimum, manifest,
  checksum and version checks apply. A failed read or verification never
  switches channels. When `stable` catches up it takes precedence again.
  An installed newer version stays in place. The binary is
  downloaded as named by the manifest (`claude`, or `claude.exe` on both
  Windows targets), and made executable on Unix. A version may also publish
  `manifest.zst.json`, whose platforms name a compressed `claude.zst`; the
  engine may use it and falls back to the uncompressed binary. The manifest
  carries `manifestSignatureEnforcement`; the engine does not check a
  manifest signature: it reads the manifest over HTTPS from the official
  bucket and checks the binary against the manifest's SHA-256. It uses the
  uncompressed binary. The engine runs the managed binary with
  `DISABLE_AUTOUPDATER=1`. Sign-in stays in Claude Code's own flow.
- **Antigravity**'s asset format follows its `url`: a `.tar.gz` on macOS and
  Linux, whose `antigravity` executable is installed as `agy`; a direct
  `.exe` on Windows, installed as `agy.exe`. Any other format fails the
  install. `1.5.23` on 2026-12-03. `agy` documents background self-updates
  during ordinary runs. Checked at `1.5.22` (2026-12-03, a scratch `HOME`,
  no network): `agy --help`, `agy acp --help` and `agy update --help` name
  no setting, flag or environment variable that turns them off, so the
  engine passes none. A managed version is kept unchanged by its read-only
  folder (`0555` folders and executables): an update `agy` attempts can
  neither write the managed `agy`, nor put a file beside it, nor replace or
  remove it, which a test shows, so rollback holds.

**Extraction** writes only regular files and directories inside the staging
folder's `release/`. Each name is checked one `/`-separated part at a time,
by the same rules on every platform: no `..`, absolute path or empty part;
no `\`, `:` (a drive or a Windows stream), control character or other
character Windows refuses; no part ending in `.` or a space; no Windows
device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`,
`COM¹`–`COM³`, `LPT¹`–`LPT³`, any case, any extension); and no name the
engine writes itself (`.owner`, `.download`, `.verified.json`, `.in-use`),
in any case, at the top. Each destination is
built from those parts under the folder, through no link. A symlink or hard
link to a file unpacked before it, inside the folder, is written as a copy
of that file; any other link, and any other kind of entry (device, FIFO), is
refused. What is read and written is bounded: 8 GiB written (copies of
links included), 100,000 entries, 1 MiB of metadata (headers, long names,
PAX records) per entry, and the decompressed stream as a whole, each checked
before more is read. A refused entry fails the install and removes the
staging folder.

### Reference versions

Each harness has one version record, compiled into the installs
(`crates/install/src/versions.rs`) and reported in each `HarnessState`:
its **Minimum Version**, the oldest release it accepts, and its **Tested
Version**, the release its tests and recorded data are taken at. Nothing
of it is written to the shared folder.

| Harness | Tested Version | Minimum Version |
| --- | --- | --- |
| Codex | `0.174.0` (`rust-v0.174.0`; macOS package `codex-package-aarch64-apple-darwin.tar.gz`, sha256 `60613f4f92d319ffc3065b8c07bb1339069eaec7b8e29050c69aed1f59224ef5`), at which the [protocol schema](../crates/engine/src/protocol/codex_app_server_protocol.schemas.json) is generated | `0.174.0` |
| Claude Code | `2.1.337` | `2.1.337` |
| Antigravity | `1.5.22` | `1.5.22` |

Every harness is held to its record the same way. A release below the
Minimum Version is refused on install, update and roll back, and an active
one, whoever made it active, is `Incompatible` and never started. Moving a
Tested or Minimum Version is a deliberate change, made with release
qualification (and, for Codex, regenerated protocol types). A newer release
the person installs runs if it is at or above the minimum.
