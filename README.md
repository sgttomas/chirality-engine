# Chirality engine

> **Project closed on 20 December 2026.** Chirality has chosen T3 Code
> for future agent work. The last published Engine milestone was
> [v0.5.0](https://github.com/sgttomas/chirality-engine/releases/tag/v0.5.0).
> This guide describes the final development tree, including unreleased
> changes. See the [closeout and handover](CLOSEOUT.md) before reuse.

Applications embed Chirality Engine as a Rust library to run Codex, Claude
Code or Antigravity. A host chooses which [tools](docs/harnesses.md#application-tools)
to offer agents and what each call may read or change. Engine supplies
reusable interface parts for conversations, workflows, questions, approvals
and inspecting changes. See the [product requirements](docs/PRD.md).

| Part | Where | Name |
| --- | --- | --- |
| The engine | `crates/engine` | crate `chirality-engine` |
| Contained sessions | `crates/adapters` | `chirality_engine_adapters::contained` and `codex::contained` |
| Verified launch | `crates/anchor` | crate `chirality-engine-anchor` |
| The Tauri adapter | `crates/tauri` | crate `chirality-engine-tauri` |
| The interface parts | `packages/ui` | package `@chirality/engine-ui` |

[Chirality App](https://github.com/sgttomas/chirality-app) uses Engine for
its general-purpose scratchpad. Workflow is its first instrument. Other
applications embed Engine directly and can compose their own interface or
use the Rust API alone. [Contained hosts](docs/embedding.md) supply their own
launch, sandbox and transport.

[Chirality at scale](docs/chirality-at-scale.md) is a design paper about how
people and agents could discover dependencies across independently managed work.

## Acknowledgements

T3 Code guided the design of Chirality’s harness adapters and conversation
interface. Its source is licensed under the MIT License, Copyright (c) 2026
T3 Tools Inc. Chirality is an independent, unofficial project. It is not
affiliated with, endorsed by, or maintained by T3 Tools, Inc.

[T3 Code source](https://github.com/pingdotgg/t3code) · [Full MIT notice](THIRD_PARTY_NOTICES.md#t3-code)

## Using the parts in an application

Pin one engine revision for both. In Cargo:

```toml
chirality-engine-tauri = { git = "ssh://git@github.com/sgttomas/chirality-engine.git", rev = "<revision>" }
```

with `[net] git-fetch-with-cli = true` in `.cargo/config.toml`. In npm:

```json
"@chirality/engine-ui": "git+ssh://git@github.com/sgttomas/chirality-engine.git#<revision>::path:packages/ui"
```

The Rust side: the adapter and the three desktop plugins the interface uses,
on the app's Tauri builder.

```toml
tauri = "2"
tauri-plugin-dialog = "2"
tauri-plugin-notification = "2"
tauri-plugin-opener = "2"
```

```rust
tauri::Builder::default()
    .plugin(chirality_engine_tauri::plugin(|app| Ok(engine_config(app)?)))
    .invoke_handler(chirality_engine_tauri::commands(tauri::generate_handler![/* the app's own */]))
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_notification::init())
    .plugin(tauri_plugin_opener::init())
```

`commands` answers the engine's commands, each named `engine:<method>`, and
gives every other command to the app's own handler (`|_| false` for none), so
the app's names never meet the engine's. The engine's commands are the app's
own, so they need no permission unless the app has its own ACL manifest
(`tauri_build::AppManifest`): then it copies the crate's
`permissions/engine.toml` into `src-tauri/permissions/` and adds
`"allow-engine"` to its capability. The plugins' commands need permission, in
`src-tauri/capabilities/default.json`, no more than the interface uses:

```json
{
  "identifier": "default",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "dialog:allow-open",
    "notification:allow-is-permission-granted",
    "notification:allow-request-permission",
    "notification:allow-notify",
    { "identifier": "opener:allow-open-url", "allow": [{ "url": "https://*" }, { "url": "http://*" }] }
  ]
}
```

By default, Engine uses the person's managed installations of Codex,
Antigravity and Claude Code in the shared Chirality folder
(`EngineConfig::harnesses`, [Managed harnesses](docs/harnesses.md#managed-harnesses-v040));
the snapshot gives each one's state. Tests and specialized hosts can name an
executable instead, in Rust only:

```rust
use chirality_engine_tauri::chirality_engine::{Harness, HarnessConfig, HarnessesConfig};

let harnesses = HarnessesConfig {
    each: [(Harness::ClaudeCode, HarnessConfig { path_override: Some(claude_path), ..HarnessConfig::default() })].into(),
    ..HarnessesConfig::default()
};
```

For live sign-in and acceptance steps, see [Running a Library workflow](docs/harnesses.md).
A Rust host outside Tauri uses `chirality_engine::new(config)`.

A host that needs to keep a request withdrawable while a thread is busy
can [start a turn only when idle](docs/harnesses.md#starting-a-turn-only-when-idle)
with `Engine::try_start_turn` or `EngineClient.tryStartTurn`.

The engine starts with the app and never waits for Codex: Codex starts in the
background when it is installed and projects exist, otherwise when a project
is added, the person signs in or a Codex thread is started; quitting ends
Codex, started or still starting.

The interface ships as TypeScript and CSS for the app's Vite build; it brings
`@tauri-apps/api` and the three plugins' packages itself, and needs `react` and
`react-dom` 19. A `Store` over `tauriEngine` and `tauriHost`
(`@chirality/engine-ui/tauri`), started, inside an `EngineProvider`, which
shows the parts once the store has the engine's first snapshot; the design
tokens (`@chirality/engine-ui/tokens.css`) imported once, and
`@chirality/engine-ui/page.css` when the parts fill the window; then the
`StandardLayout` or the parts the app wants (`Conversation`, `Turns`,
`Composer`, `ThreadList`, `RightPanel` with its own tabs, `FirstUse`,
`SignIn`, ...):

```tsx
const store = new Store(tauriEngine, tauriHost);
createRoot(root).render(<EngineProvider store={store}><StandardLayout brand="My app" /></EngineProvider>);
void store.start();
```

`EngineProvider` adds no markup. `StandardLayout` and `Conversation` bring
their own theme region. When composing smaller parts, wrap just those parts
in `EngineRegion` so the application's other controls keep their own styles.
For a host with its own rendering, `@chirality/engine-ui/state` exports the
client, store, hooks and conversation scope without CSS.

Inside one provider, each `ConversationScope` shows a project and thread
independently. Pass `thread={null}` for a new conversation. `onOpenThread`
receives the id when the person follows a link, forks or starts a thread.
Without that callback, navigation changes the store's default selection.
Unscoped parts follow that selection.

```tsx
<EngineProvider store={store}>
  <button onClick={save}>Save</button>
  {panes.map((pane) => (
    <ConversationScope key={pane.id} project={pane.project} thread={pane.thread} onOpenThread={pane.open}>
      <EngineRegion><Turns /><Composer /></EngineRegion>
    </ConversationScope>
  ))}
</EngineProvider>
```

Every engine event reaches the interface numbered, with a mark after each
burst. On a gap or a mark past what arrived, the store reads the snapshot
and each thread still in view again.
A thread read returns history from that thread's harness and a sequence
number so the view can skip events it already holds. For example, if Codex
did not keep a reply cut short by Stop, its text remains in the open view
but disappears when the thread is read again.
`@chirality/engine-ui/fake` runs an interface in a
browser on a scripted engine; `@chirality/engine-ui/testing` (with
`@testing-library/react`) has the data the engine produced from recorded Codex
sessions and a transport that replays it. The IBM Plex font licence is shipped
at the package root as `@chirality/engine-ui/LICENSE-IBM-Plex-OFL.txt` for
applications bundling the fonts.

## Checks

```sh
cargo test --workspace          # engine replays; with the variables below, also against the real harnesses
cd packages/ui && npm ci && npm run typecheck && npm test
npm run consumer                # packs the package and builds a minimal Tauri interface from a clean install
npm run bindings                # regenerates the TypeScript bindings from the engine's types
```

The tests that run a real harness at its Tested Version, or read a Library edition, are skipped
unless these name them:

| Variable | What it names |
| --- | --- |
| `CHIRALITY_TEST_CODEX` | The `codex` binary at its Tested Version (see [Reference versions](docs/harnesses.md#reference-versions)) |
| `CHIRALITY_TEST_AGY` | The installed Antigravity executable for the loopback ACP workflow test |
| `CHIRALITY_TEST_CLAUDE` | The installed Claude Code executable for the loopback Messages workflow test |
| `CHIRALITY_TEST_LIBRARY` | A Chirality Library edition's `workflows` folder |
| `CHIRALITY_TEST_SCRATCH` | Where those runs keep their folders; a folder in the system's temporary directory by default |

Recording the transcripts again (`cargo test -p chirality-engine record_transcripts -- --ignored`)
needs `CHIRALITY_TEST_CODEX`.

## Licence

MIT; see [LICENSE](LICENSE).
