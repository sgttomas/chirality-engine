# Running a Library workflow with a user-installed harness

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
