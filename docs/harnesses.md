# Running a Library workflow with a user-installed harness

Built today: the host names each executable, as below. Designed for v0.4.0:
the engine installs and updates each harness itself
([Managed harnesses](#managed-harnesses-v040-designed)), which replaces the
host-named paths.

In the desktop app, the executable paths belong to the host's Rust
configuration. Register `chirality_engine_tauri::plugin_with_harnesses` with
the existing engine configuration and a `HarnessConfig`. Use the same engine
revision for the Cargo dependency and `@chirality/engine-ui`. The standard
layout supplies the harness picker. Apps that copied `permissions/engine.toml`
into a custom ACL must refresh that copy.

For Antigravity, set `HarnessConfig::antigravity` to the installed CLI.
For the owner's live check, run the following in a terminal as the desktop user,
using the same executable and profile as the app.

```sh
"/path/to/agy" acp --login
```

Google supplies the models and settings available to this account. Chirality
starts the executable with `acp` and uses its stdio connection.
[Google’s ACP guide](https://antigravity.google/docs/cli/acp/) · [Antigravity terms](https://antigravity.google/terms/)

For Claude Code, set `HarnessConfig::claude_code` to the installed `claude`
executable. The person can run the official sign-in in a terminal, or use one
of Claude Code’s other built-in authentication methods.

```sh
"/path/to/claude" auth login
```

Chirality uses the binary’s streaming CLI. The product runs the binary under
Anthropic’s Commercial Terms. The end user’s own account or provider is
billed directly. [Claude Code product terms](https://code.claude.com/docs/en/legal-and-compliance#can-customers-offer-claude-code-in-their-products) · [Programmatic CLI](https://code.claude.com/docs/en/headless)

Rust hosts that exhaustively match the engine's request or answer enums should
handle the native choice and form variants when adopting this revision. Hosts
that construct snapshots or thread summaries by literal also need the new
optional harness fields.

## Application tools

Set `EngineConfig::tools` to the application's `AppTools`. The ordinary
`plugin_with_harnesses` and `Engine::new_with_harnesses` constructors offer
that catalog to Claude Code and Antigravity alongside their native tools.
The official CLIs manage approvals. On opening or resuming a native session,
the engine supplies a fresh loopback MCP endpoint via stdio. Antigravity
1.5.22 can retain registration details in its private session database. Close
revokes the endpoint; the old header grants no authority to a reopened session.

A host can request Claude Code's restricted tool launch with
`plugin_with_native_options(config, options)` or
`Engine::new_with_native_options(config, harnesses, options)`. Set
`options.claude_code_tool_policy` to `ClaudeToolPolicy::ApplicationCatalog`.
That policy requires an application catalog. The adapter waits for Claude to
confirm the server's dynamic registration and tool names. Administrative
policy can refuse the configuration. The effective tools a model sees depend
on its runtime; scripted qualification inspects that model request.

For Antigravity, `options.antigravity_agent` selects an existing named agent
in the host-controlled project. The caller supplies its definition in
`.agents/agents/<name>.md`. An eager MCP tool declaration can expose a domain
operation directly; the ordinary lazy gateway can also dispatch it. A named
agent is a launch selection. Its effective tools and resource access depend
on the runtime and can change on native resume. A host requiring a fresh
restricted session should always create one. Antigravity 1.5.13 omits the
result from some completed native tool items even when the model has already
received it.

A host that launches the supplier itself can use `chirality_engine::mcp::Bridge`.
Give the endpoint only to that supplier. Hold the lease returned by `begin`
for the active turn, revoke it on Stop, and call `close` at shutdown. Use
`start_raw` when the application needs the original argument text for exact
numeric or duplicate-key validation. The callback's MCP item ID identifies
the engine invocation. Claude Code can attach a vendor tool-use ID; the
bridge assigns the callback ID independently of that metadata. The host
retains authority over domain effects, including an operation that continues
after the supplier stops waiting for its result.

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
   the unused harness at a missing executable and relaunch. Selecting that
   harness should surface its local error and a working harness should still
   complete a turn.

The engine keeps the project, harness, native session ID and display settings
needed for routing. The supplier keeps the conversation. Use the same supplier
profile and the same app state directory after relaunch.

## Managed harnesses (v0.4.0, designed)

Designed with the owner (2026-12-03); not yet built. `SPEC.md` gives the
requirements; this is the design. A breaking change, with no deprecated forms
kept.

### What a host configures

```rust
pub struct EngineConfig {
    pub harnesses: HarnessesConfig,   // replaces `codex_bin` and the separate `HarnessConfig`
    pub codex_home: Option<PathBuf>,
    pub state_dir: PathBuf,
    pub workflow_roots: Vec<PathBuf>,
    pub codex_settings: Vec<String>,
    pub tools: Option<AppTools>,
}
pub struct HarnessesConfig {
    pub managed_dir: Option<PathBuf>, // `None`: the shared folder below
    pub allow_managed_installs: bool, // `false`: install, update and roll back are refused
    pub check_updates: bool,          // `false`: no update check leaves the machine
    pub codex: HarnessOverride,
    pub antigravity: HarnessOverride,
    pub claude_code: HarnessOverride,
}
#[derive(Default)]
pub struct HarnessOverride {
    pub path_override: Option<PathBuf>, // Rust only: tests and specialized hosts
}
```

The default is the shared folder, installs allowed, update checks on and no
overrides. `NativeHarnessOptions` is unchanged. The constructors that took a
separate `HarnessConfig` (`plugin_with_harnesses`, `Engine::new_with_harnesses`
and their native-options forms) take only `EngineConfig`.

A harness with a `path_override` is not managed: the engine probes it and
reports it `Ready` with no update or rollback, and refuses to install, update
or roll it back. Tests set it from `CHIRALITY_TEST_CODEX`,
`CHIRALITY_TEST_AGY` and `CHIRALITY_TEST_CLAUDE`.

### What the snapshot shows

```rust
pub struct Snapshot {
    pub harnesses: Vec<HarnessState>, // all three, in `Harness` order
    // `codex`, `harness_capabilities` and the old `harnesses` are removed.
    // ...
}
pub enum Event {
    Harness { state: HarnessState }, // replaces `Event::Codex`
    // ...
}
pub struct HarnessState {
    pub harness: Harness,
    pub install: InstallState,
    pub runtime: HarnessRuntime,
    pub capabilities: Vec<HarnessAction>,
}
// Tagged `state`, camelCase fields.
pub enum InstallState {
    NotInstalled,
    Installing { bytes: u64, total: Option<u64> },
    Ready { version: String, path: PathBuf, update_available: Option<String>, rollback_version: Option<String> },
    Updating { to_version: String, bytes: u64, total: Option<u64> },
    Incompatible { version: String, minimum: String, update_available: Option<String> },
    Failed { message: String },
}
pub enum HarnessRuntime {
    Idle,     // not started: Codex before its first use; no process for the others
    Starting,
    Running,
    Failed { message: String },
}
```

Codex's status (`CodexStatus`) moves into its `HarnessState`. `Failed` holds
the engine's message for a failed download, checksum, extraction or probe,
never a supplier's page.

### What a host or the interface calls

```rust
impl Engine {
    pub async fn check_harness_updates(&self) -> Result<()>;
    pub async fn install_harness(&self, harness: Harness) -> Result<()>;
    pub async fn update_harness(&self, harness: Harness) -> Result<()>;
    pub async fn cancel_harness_install(&self, harness: Harness) -> Result<()>;
    pub async fn rollback_harness(&self, harness: Harness) -> Result<()>;
}
```

Each is also a Tauri command (`engine:check_harness_updates` and so on).
Install and update return once accepted; progress and the result arrive as
`Event::Harness`. `check_harness_updates` returns once each channel is read
and is `Invalid` with `check_updates` off. Nothing is checked or downloaded
until one of these is called. Codex is connected when first needed, not when
the engine is made, in `crates/engine` and `crates/tauri` both.

`FirstUse` and the harnesses view in `packages/ui` show each harness's
install state: Install, progress and Cancel, then its version, with Update
when `updateAvailable` is set and Roll back when `rollbackVersion` is. First
use works with none to three installed. Nothing else is shown.

### The shared folder

```text
<app-data>/Chirality/harnesses/
  <harness>/                 codex, antigravity, claude-code
    <version>/               one verified, extracted release
    .staging-<random>/       a download in progress
    active.json              the version in use
    .lock                    held while staging or promoting
```

`<app-data>` is the platform's per-user application data folder (on macOS,
`~/Library/Application Support`). Every Chirality application of the user
shares it, so one install serves them all.

`active.json` names the active version, its executable relative to the
version folder, its SHA-256 digest, and the previous version. It is written
to a temporary file and renamed. A promotion keeps the previous version and
removes any older than those two.

### Install and update

1. Read the channel for the running platform's target (below).
2. Download into `.staging-<random>`, reporting bytes.
3. Check the digest against the channel's checksum. A mismatch fails and
   removes the staging folder.
4. Extract, if an archive, and probe the executable: a regular file, its
   SHA-256 digest, and its version. Below the minimum is `Incompatible`.
5. Rename the staging folder to `<version>/`, then replace `active.json`.

Cancel stops at any step before 5 and removes the staging folder. Roll back
swaps the active and previous versions in `active.json`. Every launch probes
the active executable and launches through its `Anchor` (see
`docs/embedding.md`, step 3), so what was verified and shown is what runs.

A promotion leaves running turns alone. An Antigravity or Claude Code
process keeps the binary it started with, and a new session starts the
promoted one. Codex's `app-server` restarts on the promoted version once no
Codex turn runs, or at once when the person applies it.

### Release channels

Observed 2026-12-03. Only unmodified official releases are installed.

| Harness | Channel | Asset | Verified by |
| --- | --- | --- | --- |
| Codex (OpenAI) | `https://api.github.com/repos/openai/codex/releases/latest`, `rust-v*` tags | `codex-package-<target>.tar.gz` (`bin/codex` and `codex-path/`) | The asset's SHA-256 `digest`, then the version and `initialize` handshake |
| Claude Code (Anthropic) | `https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases/{stable,latest}`, then `<version>/manifest.json` | `<version>/<platform>/claude` | `platforms.<platform>.checksum` (SHA-256), then `--version` |
| Antigravity (`agy`, Google) | `https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/<platform>.json` | `url` from `{ version, url, sha512 }`, a `.tar.gz` | `sha512`, then `--version` and the ACP handshake |

- **Codex** also publishes `.tar.zst` and, for Linux, sigstore bundles.
  Latest on 2026-12-03: `rust-v0.173.0`.
- **Claude Code** `stable` was `2.1.332` and `latest` `2.1.336`. A version
  may also publish `manifest.zst.json`, whose platforms name a compressed
  `claude.zst`; the engine may use it and falls back to the uncompressed
  binary. The manifest carries `manifestSignatureEnforcement`; whether the
  engine checks a signature is settled when this is built. The engine runs
  the managed binary with `DISABLE_AUTOUPDATER=1`. Sign-in stays in Claude
  Code's own flow.
- **Antigravity** platforms are `darwin_arm64`, `darwin_amd64`,
  `linux_arm64`, `linux_amd64`, `linux_arm64_musl`, `linux_amd64_musl`,
  `windows_amd64` and `windows_arm64`; `1.5.23` on 2026-12-03. `agy`
  documents background self-updates during ordinary runs. Before managed
  Antigravity installs ship, the build verifies how a managed version is kept
  unchanged (a setting, an environment variable, or a read-only version
  folder), so rollback holds.

### Reference versions

| Harness | Reference | Minimum |
| --- | --- | --- |
| Codex | `0.171.0`, the pin in `SPEC.md`; protocol types generated here | `0.171.0` |
| Antigravity | Exercised at `1.5.22`; recorded at qualification | Recorded at qualification |
| Claude Code | Recorded at qualification | Recorded at qualification |

Moving a reference version is a deliberate change, made with release
qualification (and, for Codex, regenerated protocol types). A newer release
the person installs runs if it is at or above the minimum.
