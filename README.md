# Chirality engine

A Rust engine that runs the chosen agent harness and gives an application a
built-in agent working on workflows, with the parts an application builds its
interface from. See [SPEC.md](SPEC.md).

| Part | Where | Name |
| --- | --- | --- |
| The engine | `crates/engine` | crate `chirality-engine` |
| The embedded engine | `crates/embedded` | crate `chirality-engine-embedded` (re-exported as `chirality_engine::embedded`) |
| The Tauri adapter | `crates/tauri` | crate `chirality-engine-tauri` |
| The interface parts | `packages/ui` | package `@chirality/engine-ui` |

The Chirality App (`sgttomas/chirality-app`) is the plain application built
from them.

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

To offer Antigravity and Claude Code, register `plugin_with_harnesses` in place of
`plugin`. The closure returns the existing Codex configuration together with
the additional executable paths. Desktop applications can pass an absolute
path for a CLI installed outside the GUI process’s `PATH`.

```rust
use chirality_engine_tauri::{chirality_engine::HarnessConfig, plugin_with_harnesses};

let harnesses = HarnessConfig {
    antigravity: Some(agy_path),
    claude_code: Some(claude_path),
};
let plugin = plugin_with_harnesses(move |app| Ok((engine_config(app)?, harnesses)));
```

For live sign-in and acceptance steps, see [Running a Library workflow](docs/harnesses.md).
A Rust host outside Tauri uses `Engine::new_with_harnesses(config, harnesses)`
and starts the Codex connection with `connect()`. The original `plugin` and
`EngineConfig` continue to work for Codex applications.

The engine starts with the app, and the window can show before Codex has
started; quitting ends Codex, started or still starting.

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

The parts' styles and the theme (`applyTheme`) apply only on and inside the
`EngineProvider`'s root. Every engine event reaches the interface numbered,
and after each burst a mark with the last number sent; on a gap, or a mark
past what arrived, the store reads the snapshot and the thread in view again.
A thread read is Codex's history, numbered from before the read; a view
skips the events it already holds. Text Codex did not keep (a reply a Stop
cut short) is in the view while it is open, and not when the thread is read
again. `@chirality/engine-ui/fake` runs an interface in a
browser on a scripted engine; `@chirality/engine-ui/testing` (with
`@testing-library/react`) has the data the engine produced from recorded Codex
sessions and a transport that replays it. The IBM Plex font licence is shipped
at the package root as `@chirality/engine-ui/LICENSE-IBM-Plex-OFL.txt` for
applications bundling the fonts.

## Checks

```sh
cargo test --workspace          # engine replays; with the variables below, also against the pinned Codex
cd packages/ui && npm ci && npm run typecheck && npm test
npm run consumer                # packs the package and builds a minimal Tauri interface from a clean install
npm run bindings                # regenerates the TypeScript bindings from the engine's types
```

The tests that run the pinned Codex, or read a Library edition, are skipped
unless these name them:

| Variable | What it names |
| --- | --- |
| `CHIRALITY_TEST_CODEX` | The pinned `codex` binary (see the Supplier in `SPEC.md`) |
| `CHIRALITY_TEST_AGY` | The installed Antigravity executable for the loopback ACP workflow test |
| `CHIRALITY_TEST_CLAUDE` | The installed Claude Code executable for the loopback Messages workflow test |
| `CHIRALITY_TEST_LIBRARY` | A Chirality Library edition's `workflows` folder |
| `CHIRALITY_TEST_SCRATCH` | Where those runs keep their folders; a folder in the system's temporary directory by default |

Recording the transcripts again (`cargo test -p chirality-engine record_transcripts -- --ignored`)
needs `CHIRALITY_TEST_CODEX`.

## Licence

MIT; see [LICENSE](LICENSE).
