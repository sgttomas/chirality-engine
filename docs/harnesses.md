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

Rust hosts that exhaustively match the engine's request or answer enums should
handle the native choice and form variants when adopting this revision. Hosts
that construct snapshots or thread summaries by literal also need the new
optional harness fields.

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

## Verify a live installation

1. Add an empty project folder. Start a new thread and choose **Antigravity**.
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
