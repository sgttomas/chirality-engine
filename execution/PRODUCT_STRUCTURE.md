# chirality-engine — Product Structure, Interface Register and Allocation

> **Historical allocation.** This register describes the final Engine
> implementation and the plans that led to it. See the [closeout](../CLOSEOUT.md)
> for the project's standing and the limits of verification.

**Current allocation.** See [§6](#6-conditional-turn-admission) for conditional
turn admission and [§5](#5-current-allocation-for-the-eight-comparisons)
for the test-only work accepted in [#107](https://github.com/sgttomas/chirality-engine/pull/107).
The live product contracts remain in §§1–2. Sections 3–4 describe the
earlier allocation and target.

**Original structure.** Ratified under the accepted `v0.5.0` decomposition
(`execution/_Decomposition/DECOMPOSITION.md`, commit `71cca8f`, PR #47).
Method: `workflows/software-decomp` and `workflows/project-setup` of
`sgttomas/chirality-library` at commit
`b5304652a084a574d69338180e8d8aaefe6e823c`.

The live tables in §§1–2 bind Modules and Interfaces to the tracked build
packages and definer paths. The full target `MustHold` contracts are
carried in §4 below (outside the tables
`.github/scripts/product-structure.mjs` parses, mirroring
`execution/_Decomposition/DECOMPOSITION.md` §§11–12); each carving or
Module-changing Deliverable adds or updates its live rows in §§1–2 in the
change that creates its crate or defining files. Completed `v0.1`–`v0.4` work
is not backfilled into Packages or Deliverables.

## 1. Product Structure

### Reading the tables

- `DependsOn`: comma-separated `MOD-NN`, or `-` for none.
- *Path token.* A backticked, repository-relative path. Without `*` it names
  a file, or every file under it if it is a directory. With `*` it is a glob:
  `**/` matches zero or more whole directories and `*` matches any characters
  within one path segment.
- `Package` names one workspace crate or npm package in backticks. Only an
  external Module uses `-`. Each local package belongs to one Module. Cargo
  metadata gives crate roots and normal and build dependencies, including
  renamed, inherited and target-specific dependencies. Development dependencies
  affect test selection only.
- *Outside the product partition.* Each `Root` is a path token or the literal
  `(top-level files)`, which matches every file at the repository root.
- *One home.* Each tracked file belongs to exactly one Module or outside
  root. A Rust crate includes its tree except declared outside test and
  fixture directories (`tests`, `fixtures`, `src/testkit`). An npm package
  includes the tracked files it packs. A packed file also listed outside
  fails the check. Rust unit tests beside product code count toward the
  600-line limit on Module-owned `.rs`, `.ts` and `.tsx` files.
- *Recorded departures.* No dependency departures are permitted. The table
  must be empty.
- `HighConsequence`: `yes` or `no`, at Module root. High consequence is judged
  by effect, as `AGENTS.md` lists: any harness's Minimum or Tested Version
  (Codex, Claude Code and Antigravity alike) or JSON-RPC wire/protocol
  handling; approvals, questions, access levels, or tool and
  subagent permission boundaries; persistence, turn-session lifecycle or
  embedded memory bounds; generated API and Tauri IPC contracts; managed
  release verification, locking or executable launch. The flag at Module root
  is the PR router's approximation of that list, accepted by the owner; an
  Interface file in a `no` Module (generated bindings, the IPC command list)
  is still routed by its Interface row.
- `DefinedBy`: exactly one backticked token, first in the cell: a path token
  without `*`, or `external:<name>` (lowercase letters, digits, `.` and `-`,
  with the version where one is named) for a definer outside this
  repository. Text after it locates a section and is not parsed.
- `Routed with:` in an Interface's `Notes` is followed, to the end of the
  cell, by path tokens for files that carry or check part of the Interface.
  They are not definers. The PR router treats them as it treats a
  `DefinedBy` path; no other backticked text in `Notes` is parsed.

### Modules, in dependency order

| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Package | Notes |
|---|---|---|---|---|---|---|---|---|---|---|
| MOD-06 | Harness runtimes | Runs the agent: Codex app-server, Claude Code and Antigravity, each owned by another project | Their insides; the product sees their wire, command line, stored history and release channels at each Tested Version | PKG-04 | - | Separate processes | external | yes | - | `PKG-04` answers for Tested Versions and changing them. Recorded wire is in `crates/engine/fixtures` and `crates/adapters/tests/fixtures` |
| MOD-01 | Anchor & Verified Launch | Verifies and launches any harness executable by the file it hashed, as a sealed supervised child in a process group of its own | Per-platform executable anchoring (descriptor, inode, Windows handle and Job Object), the launcher seam, process-group start, cleanup and reaping | PKG-03 | MOD-06 | Rust library | exists | yes | `chirality-engine-anchor` | Crate `chirality-engine-anchor`: verified launch and its supervisor, nothing specific to a harness |
| MOD-02 | Engine Core | Exposes projects, threads, turns, the numbered events and snapshot, workflows and the person's part through one typed Rust API, and reaches each harness only through the harness ports | The store and its event numbering, the one order of every adapter's changes (the bounded event sink), thread ownership, the routing index of every harness's threads, project and workflow files, and assignment between threads (`src/assignment`): the `chirality` namespace's answers, briefs, messages and reports delivered through the turn-delivery queue with the in-message mark, read cursors, and an assigned thread's access within its assigner's ceiling | PKG-02 | - | Rust library (host process) | exists | yes | `chirality-engine-core` | Crate `chirality-engine-core`. Depends on no adapter, tool-plane, install or assembly crate, nor on any application or UI framework; its `Store` is crate-private. Defines `IF-03`, `IF-06` and `IF-13` |
| MOD-07 | MCP Tool Plane | Serves an application's tool namespaces to one supplier process or session over loopback stateless Streamable HTTP MCP, admitting each call only under its caller's own turn lease | MCP protocol handling, the bearer, per-caller leases and caller attribution (shared-process and session-bound endpoints), the bounds and the encoding reservation, request-ID reuse per (caller, server, id), and a contained session's endpoint: its reserved record and the refusals it tells | PKG-05 | MOD-02 | Rust library (loopback listener) | exists | yes | `chirality-engine-mcp` | Crate `chirality-engine-mcp`, re-exported as `chirality_engine::mcp` by `MOD-10` and as `chirality_engine_adapters::mcp` by `MOD-09`. Depends only on `crates/core` among workspace crates, and nothing it depends on reaches it (its `graph_tests`). Defines `IF-10` |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports, in standard and contained mode | The contained session contract and its bounded wire, ledger and terminal cause (`src/contained`, `IF-14`) and each harness's contained mode (`src/codex/contained`, `src/harness/{claude,antigravity}/contained.rs`); each supplier's wire: the Codex app-server protocol, session, restart and account (`src/codex`), Claude Code and Antigravity sessions (`src/harness`), the frame transport seam (`src/frames.rs`), each supplier's tool-plane endpoint and its leases (one shared-process endpoint per Codex app-server, `src/codex/plane.rs`; one session-bound endpoint per native session), and what an adapter needs of its installation and launch (`src/installed.rs`) | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07 | Rust library (host process) | exists | yes | `chirality-engine-adapters` | Crate `chirality-engine-adapters`. No managed-install, download or archive code: the assembly gives it install state through `IF-13` and launches through the `IF-01` launcher seam. Internals the engine's tests reach sit behind its Cargo feature `testkit`, which a release build refuses |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder | The shared folder, release channels, download, checksum and version probe, staging and promotion, roll back, pruning and leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library (host process) | exists | yes | `chirality-engine-install` | Crate `chirality-engine-install`. Provides `IF-04` and implements `IF-13` `HarnessInstalls` (`InstallsPort`); opens every staged and active executable through `IF-01` `Anchor` and launches nothing. Depends only on `crates/anchor` and `crates/core` among workspace crates, and no adapter depends on it. Internals the engine's tests reach, and release channels read over loopback HTTP, sit behind its Cargo feature `testkit`, which a release build refuses |
| MOD-10 | Desktop Assembly | Wires the core, the managed installs and each harness's adapter into one engine for desktop applications, and composes the launcher seam the adapters use from the managed installs and `Anchor` | Which adapters and install provider a desktop engine has, and how a managed (leased) or `path_override` (unleased) launch is composed | PKG-02 | MOD-01, MOD-02, MOD-06, MOD-07, MOD-08, MOD-09 | Rust library (host process) | exists | yes | `chirality-engine` | Crate `chirality-engine`: `chirality_engine::new` and `start`, re-exporting `IF-03` and `mcp` (`IF-10`); defines `IF-17`. Holds no install code: it gives the adapters `MOD-08`'s install state and composes their launches (`src/managed.rs`). It binds the core's `chirality` namespace (`IF-06`) alongside application tools by default. A restricted Claude Code launch serves the application catalog alone. `src/protocol` keeps the Codex protocol schema at its Tested Version, which the testkit checks against |
| MOD-04 | Tauri IPC Adapter | Carries every IPC-callable engine operation across the Tauri IPC boundary as an `engine:<method>` command, forwards events to the webview with marks, and makes and shuts down the engine with the app | The Tauri command registry, ACL permission set, event forwarding and app lifecycle hooks | PKG-07 | MOD-10 | Rust / Tauri desktop host | exists | yes | `chirality-engine-tauri` | Crate `chirality-engine-tauri`. Makes its engine with `chirality_engine::new` (`IF-17`); its source names only `IF-03` and `IF-17` |
| MOD-05 | Interface Package (`@chirality/engine-ui`) | Gives applications the engine client, generated types, the engine half of the state and the interface parts, and the standard layout composed from them | Host transport (Tauri invoke/listen, recorded engine data), state reduction from numbered events, the parts' layout and styles | PKG-07 | MOD-02, MOD-04 | TypeScript / React webview | exists | no | `@chirality/engine-ui` | Its files are what `npm pack` packs. Generated `packages/ui/src/engine/bindings` and its barrel `packages/ui/src/engine/types.ts` (`IF-03`) and `packages/ui/src/engine/commands.ts` (`IF-07`) are routed by their Interface rows and the zero-drift check. `src/fake` and `src/testing` ship as package exports, so they are product |

Every target `v0.5.0` Module is now a crate of its own: `DEL-05-01` carved
`MOD-07` (`crates/mcp`) out of `crates/adapters`. Staged exceptions are
specified in `execution/_Decomposition/DECOMPOSITION.md` §11 and §4 below.

### Outside the product partition

| Root | What it is |
|---|---|
| (top-level files) | Root `*.md`, `LICENSE`, workspace `Cargo.toml` and `Cargo.lock` |
| `.github` | CI workflows and scripts |
| `docs` | Design documents |
| `execution` | This structure, decomposition registers and Deliverable localities |
| `crates/mcp/tests` | Integration tests of `MOD-07`: its encoding within the stated reservation, under a counting allocator |
| `crates/adapters/tests` | Integration tests of `MOD-09`: the allocation baseline of one recorded turn; contained sessions (`IF-14`) on recorded frames for all three harnesses, and their memory under a counting allocator; the recordings and the configuration they were made with, in `tests/fixtures` |
| `crates/install/src/testkit` | Test-only helpers (`testkit` feature) that the tests of `MOD-08` and `MOD-10` set up shared folders with |
| `crates/engine/src/testkit` | Test-only harness (`#[cfg(test)]`) for the assembled engine: `MOD-02`, `MOD-09` and `MOD-10` |
| `crates/engine/fixtures` | Recorded Codex transcripts, and recorded Claude Code and Antigravity frames, for engine tests |
| `crates/tauri/tests` | Headless adapter tests of `MOD-04` |
| `packages/ui/scripts` | Bindings index and consumer-check scripts, not shipped |
| `packages/ui/package-lock.json` | Lockfile of `MOD-05`'s development install, not shipped |
| `packages/ui/tsconfig.json` | Typecheck configuration, not shipped |
| `packages/ui/vite.config.ts` | Test runner configuration, not shipped |
| `packages/ui/src/test-setup.ts` | Test setup, not shipped |
| `packages/ui/src/testing/overlap-data` | Data for `MOD-05`'s own tests, not shipped |
| `packages/ui/src/**/*.test.ts` | Tests of `MOD-05`, not shipped |
| `packages/ui/src/**/*.test.tsx` | Tests of `MOD-05`, not shipped |
| `packages/ui/src/**/*.test-helpers.ts` | Test helpers of `MOD-05`, not shipped |

### Recorded departures from dependency order

| From | To | Path | Reason |
|---|---|---|---|

## 2. Interface Register

Grouped by provider. No consuming Deliverable is named.

| InterfaceID | ProviderModuleID | Kind | Offers | MustHold | DefinedBy | ChangeRule | Standing | Notes |
|---|---|---|---|---|---|---|---|---|
| IF-09 | MOD-06 | process | Codex app-server JSON-RPC over stdio | The engine speaks only what the Tested Version offers; recorded transcripts agree with it | `external:codex-0.174.0` | in step | exists | Protocol types are generated with `codex app-server generate-json-schema --experimental` |
| IF-11 | MOD-06 | process | Antigravity `agy acp`: the Agent Client Protocol over stdio, including `authenticate` with the advertised browser method | The engine speaks only what the Tested Version offers | `external:agy-1.5.22` | in step | exists | Observed at `1.5.22` in decomposition probes. `crates/install/src/versions.rs` defines the Tested and Minimum Versions listed in `docs/harnesses.md` §Reference versions. |
| IF-12 | MOD-06 | process | Claude Code `claude`: the streaming CLI's JSON stream over stdio and supplier browser sign-in through `auth login` | The engine speaks only what the Tested Version offers | `external:claude-code-2.1.337` | in step | exists | Observed at `2.1.337` in decomposition probes. `crates/install/src/versions.rs` defines the Tested and Minimum Versions listed in `docs/harnesses.md` §Reference versions. |
| IF-15 | MOD-06 | stored format | Claude Code's project-keyed JSONL session history under the supplier's profile | The engine reads it and never writes it. The layout read is the one at the Tested Version | `external:claude-code-2.1.337` | in step | exists | Read by the Claude Code adapter |
| IF-16 | MOD-06 | network | Each supplier's official release channel: release manifest, download, published digest, and the installed binary's `--version` output | A release is accepted only when its digest matches the channel's and its version probe answers the expected version | `docs/harnesses.md` §Release channels | in step | exists | Read by `MOD-08` |
| IF-01 | MOD-01 | cross-repository | `probe`, `Anchor` and the launcher seam: digest an executable, then run exactly the file that was hashed. `Anchor::spawn` is the one way to launch and returns a sealed `SupervisedChild`, the supplier's pipes and a `Stop`, which nothing else constructs. A launch may name a host launch wrapper (`SpawnSpec::wrapper`, a `Wrapper`), and `Anchor::canonical_path` gives, before spawn, the one path a deny-by-default sandbox profile must allow. A test double (`SupervisedChild::double`) sits behind the Cargo feature `test-double`, which a release build refuses to compile with | Nothing runs before its digest is checked; launch goes through the held descriptor or inode (Unix) or a handle that refuses writers, `.exe` only, with the child assigned to a kill-on-close Job Object before it resumes (Windows), never a path looked up again; where a platform cannot establish this, the launch fails with a typed error. A wrapped launch runs the wrapper with its arguments, then the held-file name (on macOS `/.vol/<dev>/<ino>`, the held inode), then the supplier's arguments, never the original pathname, in the supplier's process group and environment; every other target refuses it with `NoHeldFileName` before any other check and before any process starts. The supervisor keeps the held file open until the child is reaped. `canonical_path` is `Changed` wherever `spawn` would be, and `HardLinked` for a file with more than one name, which has no one path a sandbox matches. The wrapper binary is trusted by the host and lies outside the digest claim. One supervisor starts each supplier in a process group of its own (its Job Object on Windows), ends that group while the supplier is still unreaped, on a requested Stop and when the supplier ends on its own, only then reaps it, and tells its end only once it holds nothing more of it; nothing else waits on, kills or reaps the child, and dropping every handle to a supplier stops it. A turn-level Stop on the shared Codex app-server asks nothing of the supervisor, so its other threads keep running. What the operating system does not allow: on Unix a process that has left the group (a session or a process group of its own) is not ended, a member still alive two seconds after it was killed is left to the system, and a supplier some other code in the process has already reaped is not touched again, nor is its group, by the supervisor or by a Stop (each asks first, without waiting, whether the supplier is still this process's own; a reap by other code between that and the signal after it is not seen) | `crates/anchor/src/lib.rs` | versioned | exists | Used by every harness launch in `MOD-09` and `MOD-10`, by `MOD-08`'s version probes, and by contained hosts at a pinned engine revision (`docs/embedding.md`, Verified launch; `docs/PRD.md` §4 REQ-004, REQ-017, REQ-021). `DEL-03-04` added the host launch wrapper. Routed with: `crates/anchor/src` |
| IF-03 | MOD-02 | cross-repository | Public Rust API (`Engine`, `EngineConfig`, `HarnessesConfig`, `AppTools`, `Harness` and `Harness::ALL`, `Snapshot`, `Event`, `Numbered` and their types, including the person's waiting messages (`QueuedMessage`, `Queued` and `Dequeued`), a harness's own subagent as one item of the turn that started it, `ItemBody::NativeSubagent`, `Engine::stop_subagent`, `HarnessCapabilities::session_settings`, `Engine::try_start_turn` and `TurnAdmission`), the IPC operation declaration and the `ts-rs` TypeScript bindings | Each IPC operation has one declaration in `crates/core/src/api/operations.rs` with its method, request and response types. Typed at every boundary with no hand-built JSON. The bindings in `packages/ui/src/engine/bindings` and their barrel `packages/ui/src/engine/types.ts` equal a fresh `npm run bindings`. A native subagent item holds at most `NATIVE_SUBAGENT_ITEMS` of what its subagent sent, within `NATIVE_SUBAGENT_BYTES` beyond the newest, counting the rest it let go | `crates/core/src/lib.rs` | versioned | exists | The core's crate root defines `Engine` and re-exports the API types; `MOD-10` re-exports them (`IF-17`, `docs/PRD.md` §4). Versioned by engine revision; applications pin one revision for engine, adapter and package together. Routed with: `crates/core/src/api.rs` `crates/core/src/api` `packages/ui/src/engine/bindings` `packages/ui/src/engine/types.ts` |
| IF-13 | MOD-02 | extension point | Harness ports: `HarnessAdapter` (open, prompt, try_start_turn, steer, interrupt, stop one of its supplier's own subagents, fork, revert, rename, close, history whole or its latest turns a page at a time, answer, mark read, options, project lifecycle with the threads the core recorded and where those their supplier has not made yet were forked, account, apply update, shutdown, declared capabilities, settings for delivered messages, a call's access ceiling and an assigned thread opened within it, subagent caller) and `HarnessInstalls` (install state and lifecycle operations only), with the typed, bounded event sink (`EventSink`, `Gate`, `Update`, `SinkMode`) and thread ownership (`owner`) | The core reaches a harness only through these ports. A conditional start checks the current project, thread and delivery order. The adapter rechecks idleness at admission. It returns the admitted turn ID or withholds the prompt without steering, queueing or applying settings. A failure can leave delivery uncertain. Adapters emit through the sink and hold no direct `Store` handle, Codex included. The sink is bounded in both modes: in standard mode it waits so no event is dropped and no session ends; in contained mode exhaustion is refused as `Exhausted`. No sequence-number callback is needed because the core reads its own sequence before requesting history. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. Launches come from the `IF-01` launcher seam wired by `MOD-10`, never from `HarnessInstalls` | `crates/core/src/ports.rs` | free | exists | `MOD-08` implements `HarnessInstalls`. `MOD-09`'s `Installed` extends it with what a running supplier reads to follow its active version, and its `Launcher` is the launcher seam; `MOD-10` implements both over `MOD-08`. Routed with: `crates/core/src/sink.rs` `crates/core/src/board.rs` `crates/core/src/assemble.rs` `crates/adapters/src/installed.rs` |
| IF-04 | MOD-08 | stored format | Managed harness shared folder: `<harness>/<version>/` (read-only, `.in-use`, `.verified.json`), `.staging-*/`, `active.json`, `.lock` | `active.json` changes only by atomic rename under `.lock`; a version is not pruned while its `.in-use` lease is held; a promoted release is read-only and, for Codex, every file matches `.verified.json` before launch | `docs/harnesses.md` §The shared folder | frozen | exists | Shared by every Chirality application of the user, possibly at different engine revisions; a layout change needs a versioning decision first (`docs/PRD.md` §4 REQ-003) |
| IF-10 | MOD-07 | process | `chirality_engine::mcp::Bridge`: a loopback MCP Streamable HTTP endpoint per supplier process (Codex app-server, `Attribution::SharedProcess`) or native session (Claude Code, Antigravity, `Attribution::SessionBound`), serving `0..N` application namespaces each as its own MCP server at `/mcp/<namespace>`, with per-caller `begin` (a `TurnLease` carrying thread, turn and project), `deactivate`, `close`, `start_raw` and the stated `Limits` | The listener is loopback only. The bearer is private to the one endpoint, compared in constant time, and omitted from formatting and serialization. Discovery is allowed before the first prompt. Each call is admitted only under its caller's own active lease: a shared-process endpoint resolves the caller from `_meta.threadId` and refuses a missing or unknown one, or one whose lease is inactive, never falling back to another thread; a session-bound endpoint takes thread, turn and project from its session's lease and attributes an unidentified subagent call to that thread. A request whose headers arrived before a lease was begun is not admitted under it, so a body held past Stop is refused in the thread's next turn. Request-ID reuse is refused per `(caller, server, id)`. Every admitted call carries typed thread, turn and project and its raw arguments as sent. Payloads, concurrent calls (endpoint-wide) and call time are bounded. The encoding holds at most `Limits::encoding_reservation` = `CONNECTIONS` (32) × (`CONNECTION_BYTES` (64 KiB) + `body_bytes` (`argument_bytes` + 64 KiB) + `argument_bytes` + max(`response_bytes`, `LIST_BYTES` (1 MiB + 2 KiB))), each request within `request_reservation`. Revocation (a lease dropped, `deactivate`, `close`) refuses new calls and drops pending bridge handler futures; `close` returns once every connection and handler future has been dropped, and work the application spawned keeps its own custody. The endpoint lives as long as its supplier process or session | `crates/mcp/src/lib.rs` | versioned | exists | Used by every adapter (`MOD-09`), and public for hosts that launch a supplier themselves, re-exported by `MOD-10` (`docs/PRD.md` §3 layer 2; `docs/harnesses.md` §Application tools). Codex threads reach the shared-process endpoint through `config.mcp_servers` on start, resume and fork. A contained session's endpoint (`Bridge::start_contained`, `IF-14`) serves one namespace to one session within its own connections and catalog bytes, reserves its record and lease when it starts, and tells each refusal of a request bearing its bearer, a cancelled call's excepted, to the session. Routed with: `crates/mcp/src` `crates/adapters/src/codex/plane.rs` |
| IF-14 | MOD-09 | cross-repository | Contained session over the host's launch and frame transport: `ContainedLimits` and the bound they give (`max_bytes`), the `Catalog` and its policy, typed refusals and item classes (`mcp::Refusal`, `ItemActivity`), `ContainedEvent`, `TerminationCause`, and each harness's guarantees and contained mode (`ContainedCodex`, `ContainedClaude`, `ContainedAntigravity`) | Shares `MOD-02`'s core types, `IF-01` (behind the host's transport and the frame transport seam), `IF-10` and the `MOD-09` adapters. It keeps its own `Store`-free bounded event ring in place of `IF-13`'s `EventSink` and `Gate`, which hold the desktop `Store` a contained session must not construct, and bypasses the desktop store, snapshot, numbered events and `chirality`. Memory stays within `max_bytes`, computable from the limits before start; the session's event ring and writer, and the tool plane's record and lease, are reserved at start and never grown; channels, the ring and the tool plane's encoding count in it; exhaustion latches `Protocol(OverBudget)`. The host's source hands it each raw frame before the session reads it. Anything outside the catalog ends the session, an invoked supplier built-in and a supplier's request included, and every refusal by the tool plane of the session's own requests reaches its one cause owner; the frame that ends it is neither published nor answered. One terminal cause with fixed precedence (`External`, `Boundary`, `Protocol` = `StrictPolicy`, `Transport`, `HostClosed`): a host cause of higher rank still wins after another; readable after close; frames sent before the transport ended are classified first. No external MCP servers and no `dynamicTools`. Each harness's guarantees state its supplier's facts at its Tested Version | `crates/adapters/src/contained/mod.rs` | versioned | exists | Recordings at the Tested Versions in `crates/adapters/tests/fixtures/contained`. Routed with: `crates/adapters/src/contained` `crates/adapters/src/codex/contained` `crates/adapters/src/harness/claude/contained.rs` `crates/adapters/src/harness/antigravity/contained.rs` `crates/mcp/src/contained.rs` `docs/embedding.md` |
| IF-17 | MOD-10 | cross-repository | Crate `chirality-engine`: the plain constructors `chirality_engine::new` and `start` (each taking `EngineConfig`), and the re-export of `IF-03` | A desktop application gets a complete engine from one crate at one revision. The constructors are plain functions | `crates/engine/src/lib.rs` | versioned | exists | Replaces `Engine::new` and `Engine::new_with_native_options`; `MOD-04` builds its engine through them |
| IF-06 | MOD-02 | process | `chirality` tools offered by default on all three harnesses in standard sessions (`assign`, `message`, `threads`, `read`, `close`). Contained sessions and restricted Claude Code launches omit this namespace | An assigned thread never starts above its assigner's access (starting only at a demonstrated subset of the assigner's grants, or refused with no thread started) and rises only through the harness's own permission request to the person. A nested `assign` from an identified subagent is refused. No transcript is stored: the routing index keeps only who assigned a thread and whether that assignment is closed | `docs/assignment.md` | free | exists | Recorded in `crates/engine/fixtures/codex/assignment*.ndjson` and, for every ordered pair of harnesses, in `crates/engine/fixtures/conformance/pairs`. Routed with: `crates/core/src/assignment` |
| IF-07 | MOD-04 | cross-repository | Tauri IPC: one `engine:<method>` command per IPC-callable engine operation (28, including `engine:try_start_turn`, with `Engine::subscribe` on the event channel), the event channel with marks, the `allow-engine` permission set | The registered commands and `COMMANDS`, the `allow-engine` ACL and the typed client calls and command list are generated one to one from the single declaration in `IF-03`. Each equals a fresh `npm run bindings` | `crates/tauri/src/commands.rs` | versioned | exists | Applications copy `engine.toml` into their own manifest. Routed with: `crates/tauri/src/lib.rs` `crates/tauri/permissions/engine.toml` `packages/ui/src/engine/commands.ts` |
| IF-08 | MOD-05 | cross-repository | `@chirality/engine-ui` exports: `.` (`EngineClient` including `tryStartTurn`, `Store`, `StandardLayout`, `ItemView`, `Panel`, `FirstUse`, `Harnesses` and the other parts), `./state` (client, store, hooks and conversation scope without CSS), `./tauri`, `./fake`, `./testing`, `./tokens.css`, `./page.css`, `./LICENSE-IBM-Plex-OFL.txt` | Packs and builds in a clean consumer (`npm run consumer`); the parts use nothing the engine does not expose; the packed package holds no tests | `packages/ui/package.json` | versioned | exists | Consumed by `#<revision>::path:packages/ui` (`docs/PRD.md` §4 REQ-019). Routed with: `packages/ui/src/index.ts` `packages/ui/src/state/index.ts` `packages/ui/src/state/store.ts` `packages/ui/src/state/reduce.ts` `packages/ui/src/state/selectors.ts` `packages/ui/src/state/settings.ts` `packages/ui/src/state/drafts.ts` `packages/ui/src/state/harness.ts` `packages/ui/src/engine/client.ts` `packages/ui/src/tauri` `packages/ui/src/fake` `packages/ui/src/testing` `packages/ui/src/ui/**/*.tsx` `packages/ui/src/ui/composer/shortcuts.ts` `packages/ui/src/ui/styles/composer.css` `packages/ui/src/ui/conversation/itemView.ts` `packages/ui/src/ui/notify.ts` `packages/ui/src/ui/panel.ts` `packages/ui/src/ui/theme.ts` `packages/ui/src/ui/styles/tokens.css` `packages/ui/src/ui/styles/page.css` `packages/ui/LICENSE` `packages/ui/LICENSE-IBM-Plex-OFL.txt` |

The full ratified target `MustHold` contracts are carried in §4 below
(mirroring `execution/_Decomposition/DECOMPOSITION.md` §12).

## 3. Allocation

### Packages

| PackageID | Name | ScopeDescription | Inclusion | Exclusion |
|---|---|---|---|---|
| PKG-01 | Verification Gate & Boundary Enforcement | The checks that hold the product's boundaries on every pull request | Gate steps, boundary and size checks, gate attacks | Product code; live supplier tests (`SOW-008`) |
| PKG-02 | Engine Core & Orchestration | The harness-agnostic core and what it decides, and the desktop assembly that wires it: projects, threads, turns, events, workflows, the person's part, capabilities, routing and assignment | Core API and rules; routing index; turn-delivery queue; cross-harness assignment; desktop assembly | Supplier wire; installs; tool transport |
| PKG-03 | Harness Supply & Verified Launch | Getting a harness onto the machine and launching it: managed installs, versions, `Anchor`, launcher seam, supervisor, launch wrapper, platform seams | Shared folder, release checks, launch, process lifecycle | What happens after launch |
| PKG-04 | Harness Adapters & Test Fidelity | Speaking each supplier's wire as an equal adapter, and proving it against the real runtime | Codex, Claude Code and Antigravity adapters; tested versions; conformance suite and replay; per-harness access ceiling and subagents | Contained mode (`PKG-06`); tool transport (`PKG-05`) |
| PKG-05 | MCP Tool Plane | Carrying tools to every harness over stateless Streamable HTTP MCP | The bridge, leases, namespaces, Codex on MCP, per-tool approval, external servers, bearer handling | Tool semantics, which belong to the application |
| PKG-06 | Contained Sessions | Running a strict session for a contained host on any harness | The contained contract, contained mode per adapter, retirement of the Codex-only engine | The host's own sandbox, relay and admission |
| PKG-07 | Desktop Kit | The optional Tauri adapter and interface package | IPC commands, interface parts, `StandardLayout`, the IPC thin path | Any application's own layout or domain |

### Deliverables and Allocation

A landing is recorded against the Module in the target structure. Since
`DEL-05-01`, every target Module has its own crate. Completed pilot Deliverables
(`DEL-01-01`–`DEL-01-03`) are preserved unchanged.

| DeliverableID | PackageID | Name | ContextEnvelope | PhaseHint | Lands in |
|---|---|---|---|---|---|
| DEL-01-01 | PKG-01 | Native Module/Dependency Boundary Check & Mechanical PR Diff Router | M | 0 (completed) | none (completed) |
| DEL-01-02 | PKG-01 | Fast Purpose-Bound PR Gate, Coverage/Mutation & Failing-Main Disarm | M | 0 (completed) | none (completed; test-only additions inside Module roots) |
| DEL-01-03 | PKG-01 | Adversarial Gate-Attack Regression Suite | M | 0 (completed) | none (completed) |
| DEL-01-04 | PKG-01 | Native Boundary and Module-Size Checks | M | 6 | none |
| DEL-02-01 | PKG-02 | Harness-Agnostic Core and Harness Ports | L | 2 (coupled core) | MOD-02 changes (own crate; defines IF-13; IF-03 kept as is); MOD-09 changes (carved; Claude Code and Antigravity onto IF-13); MOD-07 changes (`mcp` moves into `crates/adapters` as its interim home); MOD-10 adds (assembly; defines IF-17); MOD-04 changes (constructor calls) |
| DEL-02-02 | PKG-02 | Unified Routing Index | M | 2 | MOD-02 changes (routing index); MOD-09 removes (`harness-threads.json` index) |
| DEL-02-03 | PKG-02 | Capability Flags and Shared Turn-Delivery Queue | M | 2 | MOD-02 changes (IF-03, IF-13, queue); MOD-09 changes (declarations); MOD-05 changes (generated bindings) |
| DEL-02-04 | PKG-02 | Cross-Harness Assignment in the Core | L | 4 | MOD-02 changes (assignment; IF-06; routing fields); MOD-03 removes; MOD-09 changes (removes IF-05 and `chirality` `dynamicTools`); MOD-10 changes (wiring); MOD-05 changes (generated bindings; assignment replay data) |
| DEL-02-05 | PKG-02 | Harness-Neutral Public API | M | 2 | MOD-02 changes (IF-03); MOD-04 changes; MOD-05 changes (generated bindings; client and parts); MOD-09 changes; MOD-10 changes |
| DEL-03-01 | PKG-03 | Minimum and Tested Versions | S | 2 | MOD-08 changes; MOD-02 changes (IF-03 version fields); MOD-05 changes (generated bindings) |
| DEL-03-02 | PKG-03 | Managed Installs Module | M | 2 | MOD-08 adds; MOD-10 changes (launcher wiring); MOD-10 removes (install code) |
| DEL-03-03 | PKG-03 | Anchor Crate, Launcher Seam and Process-Group Supervisor | M | 1 | MOD-01 changes (own crate; defines the launcher seam and supervisor in IF-01); MOD-09 changes (all adapters onto `MOD-01` pipes and the frame transport seam) |
| DEL-03-04 | PKG-03 | Host Launch Wrapper | S | 5 | MOD-01 changes (IF-01 wrapper) |
| DEL-04-01 | PKG-04 | Codex Tested Version 0.174.0 | M | 1 | MOD-06 changes (IF-09 Tested Version); MOD-09 changes (protocol types); MOD-08 changes (Codex minimum) |
| DEL-04-02 | PKG-04 | Shared Adapter Conformance Suite and Replay | M | 1 | MOD-05 changes (shipped replay data in `src/testing/engine-data`) |
| DEL-04-03 | PKG-04 | Codex Adapter on the Harness Ports | L | 2 (coupled core) | MOD-09 adds (Codex adapter; IF-05 provider); MOD-02 removes (Codex session and `Store`); MOD-03 changes (moves beside Codex) |
| DEL-04-04 | PKG-04 | Access Ceiling per Adapter | M | 4 | MOD-09 changes |
| DEL-04-05 | PKG-04 | Subagent Visibility and Fork on Claude Code and Antigravity | M | 4 | MOD-02 changes (IF-03 native subagent item and `stop_subagent`; IF-13 port methods, a supplier's own turn and a fork point in the sink; the routing index keeps a fork point; the turn-delivery queue); MOD-04 changes (IF-07 command); MOD-09 changes; MOD-05 changes (generated bindings; client; replay data) |
| DEL-05-01 | PKG-05 | Tool Plane Module and Per-Caller Leases | M | 3 | MOD-07 adds (carves `crates/mcp` out of `crates/adapters`; defines the IF-10 changes); MOD-02 changes (IF-03 namespaces, project on calls); MOD-09 changes (endpoint per app-server or session); MOD-05 changes (generated bindings) |
| DEL-05-02 | PKG-05 | Codex on the Tool Plane | M | 3 | MOD-02 changes (IF-03 `AppTool` per-tool approval field; IF-13 per-tool pre-approval capability); MOD-09 changes (Codex and Claude Code MCP wiring and per-tool approval; elicitation; removes application `dynamicTools`); MOD-07 changes (caller from `_meta`); MOD-05 changes (generated bindings; replay data; yes-or-no and number fields of a harness's form) |
| DEL-05-03 | PKG-05 | External MCP Servers | M | 3 | MOD-02 changes (IF-03 callback and capability flag); MOD-09 changes (wiring per adapter); MOD-05 changes (generated bindings) |
| DEL-06-01 | PKG-06 | Contained Mode Contract and Codex Contained Mode | L | 5 | MOD-09 changes (defines IF-14; `contained/`; Codex contained mode); MOD-07 changes (refusal reporting); MOD-01 removes (the separate Codex contained engine and its interface) |
| DEL-06-02 | PKG-06 | Contained Mode on Claude Code and Antigravity | M | 5 | MOD-09 contained sessions and MOD-07 discovery negotiation |
| DEL-07-01 | PKG-07 | One Declaration of IPC Operations and IPC Thin Path | M | 6 | MOD-02 changes (operation declaration); MOD-04 changes (IF-07); MOD-05 changes (generated bindings and client) |
| DEL-07-02 | PKG-07 | Harness Lifecycle in the Interface | M | 6 | MOD-05 changes |
| DEL-07-03 | PKG-07 | Conversation Parts by Capability | M | 6 | MOD-05 changes |

**Stated order.**

1. `DEL-04-01`, `DEL-03-03`, `DEL-04-02`.
2. The pre-cut gate change (below). Then the coupled core {`DEL-02-01`,
   `DEL-04-03`}, `DEL-02-02`, `DEL-03-02`, `DEL-03-01`, `DEL-02-03` and
   `DEL-02-05`.
3. `DEL-05-01`, `DEL-05-02`, `DEL-05-03`.
4. `DEL-04-04`, `DEL-02-04`, `DEL-04-05`.
5. `DEL-03-04`, `DEL-06-01`, `DEL-06-02`.
6. `DEL-07-01`, `DEL-07-02`, `DEL-07-03`, `DEL-01-04`.

### Treatments of contended Modules

Each order below matches the stated order and phase hints in
`execution/_Decomposition/DECOMPOSITION.md` §8 and §13.

- **`MOD-01` — order.** `DEL-03-03`, then `DEL-03-04`, then `DEL-06-01`. The
  removal in `DEL-06-01` is examined against `IF-01`.
- **`MOD-02` — order.** The coupled core {`DEL-02-01`, `DEL-04-03`}, then
  `DEL-02-02`, `DEL-03-01`, `DEL-02-03`, `DEL-02-05`, `DEL-05-01`, `DEL-05-02`,
  `DEL-05-03`, `DEL-02-04`, `DEL-04-05` and `DEL-07-01`. A change from outside `PKG-02` is
  examined in its review against the `MustHold` of `IF-03` and `IF-13`.
- **`MOD-07` — order.** `DEL-02-01` (interim move, no change in behaviour),
  then `DEL-05-01`, `DEL-05-02` and `DEL-06-01`. Changes from outside `PKG-05`
  are examined against `IF-10`.
- **`MOD-09` — directory lanes.** `codex/`, `claude/`, `antigravity/` and
  `contained/` are lanes.
  - **Parallel work.** Deliverables that write only disjoint lanes may run in
    parallel: `DEL-04-01` and `DEL-04-03` (`codex/`); `DEL-04-05` (`claude/`,
    `antigravity/`); `DEL-06-01` and `DEL-06-02` (`contained/` with their
    adapters, one after the other).
  - **Serialised.** Edits to shared files (`mod.rs`, the frame transport seam,
    `contained/`) and to the `Harness` enum in `IF-03` follow the stated order.
    That makes the cross-lane Deliverables serial: `DEL-03-03`, `DEL-02-01`,
    `DEL-02-02`, `DEL-02-03`, `DEL-02-05`, `DEL-05-01`, `DEL-05-02` (`codex/`,
    `claude/` and the shared capability declaration), `DEL-05-03`, `DEL-04-04`
    and `DEL-02-04`.
- **`MOD-03` — retired.** `DEL-04-03` moved it beside the Codex adapter;
  `DEL-02-04` moved assignment into `MOD-02` on every harness and removed it.
- **`MOD-08` — order.** `DEL-04-01`, then `DEL-03-02`, then `DEL-03-01`. Each
  is examined against `IF-04`.
- **`MOD-10` — order.** `DEL-02-01`, then `DEL-03-02`, `DEL-02-05` and
  `DEL-02-04`.
- **`MOD-04` — order.** `DEL-02-01`, then `DEL-02-05`, `DEL-04-05`, then `DEL-07-01`.
- **`MOD-05` — order.** `DEL-04-02`, `DEL-03-01`, `DEL-02-03`, `DEL-02-05`,
  `DEL-05-01`, `DEL-05-02`, `DEL-05-03`, `DEL-02-04`, `DEL-04-05`, `DEL-07-01`,
  `DEL-07-02`, `DEL-07-03`.
  - Generated bindings are regenerated by `npm run bindings`, held by the
    zero-drift check, and never merged by hand.
  - Replay data in `src/testing/engine-data` is written by the engine's export,
    never merged by hand, and checked by the `interface_data` comparison.

### Shared things outside the product structure

| Shared thing | Kind | Deliverables | Treatment |
|---|---|---|---|
| Workspace `Cargo.toml` members | authored | DEL-03-03 (`crates/anchor`), DEL-02-01 (`crates/core`, `crates/adapters`), DEL-03-02 (`crates/install`), DEL-05-01 (`crates/mcp`), DEL-06-01 (removes `crates/embedded`) | The stated order. Each Deliverable adds or removes only its own member lines |
| `Cargo.lock`, `packages/ui/package-lock.json` | generated | any | Regenerated by Cargo and npm, never merged by hand |
| `packages/ui/src/engine/bindings`, `types.ts`, `commands.ts`, `crates/tauri/src/commands.rs` and `crates/tauri/permissions/engine.toml` | generated (inside `MOD-04` and `MOD-05`) | the `MOD-04` and `MOD-05` landings in Allocation | Regenerated by `npm run bindings` and checked for zero drift |
| Recorded supplier frames and Codex transcripts | reference data | DEL-04-01 captures Codex; DEL-04-02 captures all three; DEL-05-02 and DEL-06-01 recapture | Recapturing is a reference-data change named in that Deliverable. The coupled core must replay them unchanged |
| Conformance scenarios | authored | DEL-04-02 creates; later Deliverables add | One file per scenario. The runner reads the folder, so adding a scenario edits no shared file |
| `.github/scripts/safety-scan.mjs`, its gate-attack test (`OBJ-003`), and `AGENTS.md` | authored | `PKG-02` | Its core-layering check held a floor of 16 core modules that named no `assignment` while `MOD-03` lived. `DEL-02-04` retired that check with `MOD-03`, on the owner's decision; the scan's other rules stay |
| `.github/scripts/*`, `.github/workflows/*` (including `thin-path.mjs` stage names) | authored | Module-carving Deliverables, DEL-01-04 (and completed `DEL-01-01`–`DEL-01-03`) | Each carving Deliverable keeps the present checks passing; the required job keeps the name `harness`. `DEL-01-04` moved product-line classification to native data before retiring the Rust module parser |
| `.github/scripts/product-structure.mjs` and this file | authored | setup; every Module-changing Deliverable | Table formats are the parser's input; a format change and its parser change land together. Each carving or Module-changing Deliverable corrects its Module's row, build package and definer path in the change that makes them true (`AGENTS.md`) |
| The `bindings` script in `packages/ui/package.json` and its assertion in `checks.yml` | authored | DEL-02-01 | Both are retargeted together when the API types leave `crates/engine` |
| Thin path (`crates/tauri/tests/thin_path.rs`, `thin-path.mjs`) | authored | DEL-07-01 | `EngineClient` starts a recorded turn over Tauri IPC (`IF-07`). An application tool answers during the turn and the interface store receives the numbered events and marks |
| `docs/PRD.md`, `AGENTS.md`, `docs/harnesses.md`, `docs/assignment.md`, `docs/embedding.md` | authored | the Deliverable whose change they describe | Each Deliverable updates the Standing and wording it changes, in the same change. `DEL-03-01` removes the "pin" wording |

### Completed `PKG-01` pilot scope and objectives

Preserved as the provenance record for `SOW-001`–`SOW-008` and
`OBJ-001`–`OBJ-003` (referenced from `execution/_Decomposition/DECOMPOSITION.md`
§3; `v0.5.0` scope `SOW-009`–`SOW-067` and objectives `OBJ-004`–`OBJ-010` live
in `execution/_Decomposition/ScopeLedger.csv` and `DECOMPOSITION.md` §§3–4).

| ID | Status | Statement | Deliverable |
|---|---|---|---|
| SOW-001 | IN | A check that every tracked product file belongs to exactly one Module and that dependencies run in the order this file records | DEL-01-01 |
| SOW-002 | IN | A deterministic router that sorts each pull request into ordinary or targeted examination, with its reasons | DEL-01-01 |
| SOW-003 | IN | A fast required gate whose every step names what it holds | DEL-01-02 |
| SOW-004 | IN | Advisory changed-line coverage and optional targeted mutation of new product code | DEL-01-02 |
| SOW-005 | IN | A thin end-to-end path runner that emits a compact, commit-bound result | DEL-01-02 |
| SOW-006 | IN | Automatic disarming of armed pull requests when `main` fails | DEL-01-02 |
| SOW-007 | IN | A permanent regression suite showing each known gate attack fails mechanically | DEL-01-03 |
| SOW-008 | OUT | Live harness tests at their Tested Versions (Codex, Antigravity, Claude Code) in the pull request gate or in `nightly.yml`; they stay on release and Tested Version qualification, as `AGENTS.md` sets | - |

| ObjectiveID | Statement |
|---|---|
| OBJ-001 | A boundary that can be checked is held by a check, not by prose |
| OBJ-002 | Every pull request is examined fast and in proportion to what it changes, by checks each of which names what it holds |
| OBJ-003 | The gate cannot be passed by weakening, skipping or hollowing out what it checks |

### Order and depth

- **Order.** Present live order is
  `MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`
  with no recorded departure: the coupled core `{DEL-02-01, DEL-04-03}`
  established `MOD-02` (`crates/core`), `MOD-09` (`crates/adapters`) and
  `MOD-10` (`crates/engine` assembly), `DEL-03-02` carved `MOD-08`
  (`crates/install`), and `DEL-05-01` carved `MOD-07` (`crates/mcp`). Target `v0.5.0` order points inward
  through ports (`IF-13`):
  `MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`,
  `DEL-02-04` retired `MOD-03` and `IF-05`.
- **Depth.** Each Rust Module becomes its own crate so Cargo's dependency graph
  enforces the boundaries (`SOW-048`), allowing `DEL-01-04` to replace the
  JavaScript source parsers with native build-graph checks. Staged exceptions
  and second implementations kept until their end condition are recorded in §4
  below and in `execution/_Decomposition/DECOMPOSITION.md` §11.

## 4. Ratified `v0.5.0` Target Structure & Proposed Interfaces

Non-parsed ratified target contracts carried directly from
`execution/_Decomposition/DECOMPOSITION.md` §§11–12 so reviewers can examine
every `v0.5.0` Module boundary, staged exception, and Interface `MustHold` in
this file without breaking `.github/scripts/boundary-check.mjs` before the
carving Deliverables create the underlying crates and files.

### Target Modules (`MOD-07`–`MOD-10`) and dependency order

All four are carved; the live rows in §1 are authoritative.

Target order (dependencies point inward through ports `IF-13`; `MOD-02`
depends on no adapter, tool-plane, install or assembly crate):
`MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`.

| TargetModule | Name | Responsibility | Hides | StewardPackageID | TargetDependsOn | Runtime | HighConsequence | TargetLocation | Carving Deliverable & Notes |
|---|---|---|---|---|---|---|---|---|---|
| MOD-07 | MCP Tool Plane | Serves tool namespaces to a supplier process over loopback stateless Streamable HTTP MCP, admitting each call only under its caller's turn lease | MCP protocol handling, the bearer, per-caller leases and attribution, bounds, request-ID reuse | PKG-05 | MOD-02 | Rust library (loopback listener) | yes | `crates/mcp` (`mcp` inside `crates/adapters` during phase 2) | `DEL-02-01` moves `mcp` into `crates/adapters` as interim home with no behaviour change; `DEL-05-01` carves `crates/mcp` |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports, in standard and contained mode | Each supplier's wire, the frame transport and replay seam, history loading, subagent projection, access mapping, contained mode (`contained/`) | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07 | Rust library | yes | `crates/adapters` (`codex/`, `claude/`, `antigravity/`, `contained/`) | Carved in `DEL-02-01` + `DEL-04-03`. Does not depend on `MOD-08`; contained hosts compile `MOD-09` without download/archive deps |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder, with Minimum and Tested Versions | The shared folder, release channels, checksum and version probe, staging and promotion, leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library | yes | `crates/install` | Carved in `DEL-03-02` behind `IF-13` `HarnessInstalls`; depends on `crates/anchor` from birth |
| MOD-10 | Desktop Assembly | Wires the core, managed installs and adapters into an engine for desktop applications, and implements the `IF-01` launcher seam from `MOD-08` and `MOD-01` for standard sessions | Which adapters and install provider a desktop engine has, and how a managed (leased) or `path_override` (unleased) launch is composed | PKG-02 | MOD-01, MOD-02, MOD-08, MOD-09 | Rust library (host process) | yes | `crates/engine` (crate `chirality-engine`) | Created in `DEL-02-01` with plain constructors `chirality_engine::new` and `start` and re-export of `IF-03` (`IF-17`); wired `MOD-03` through `IF-05` during phases 2–3, until `DEL-02-04` |

### Staged exceptions and second implementations

None remain: `DEL-02-04` removed `MOD-03`, `IF-05` and the `MOD-10 -> MOD-03`
edge, the Codex `chirality` `dynamicTools` and `assignment/delivery.rs`
beside the shared turn-delivery queue. No temporary `pub` store module was
needed in `crates/core`. `DEL-06-01` ported the separate Codex contained
engine's checks to the shared stack and removed it (`crates/embedded` and
its interface) and the last `dynamicTools`.

### Proposed Interfaces (`IF-13`, `IF-17`) and Target `MustHold` Contracts

| TargetInterface | TargetProvider | Kind | Offers | Target `MustHold` | Defining / Evolving Deliverable | ChangeRule | TargetStanding |
|---|---|---|---|---|---|---|---|
| IF-13 | MOD-02 | extension point | Harness ports: `HarnessAdapter` (open, prompt, steer, interrupt, fork, close, history, supplier requests and answers, capability flags, access ceiling, subagent caller, standard or contained mode, typed event sink) and `HarnessInstalls` (install state and lifecycle operations only) | The core reaches a harness only through these ports. Adapters emit through the sink and hold no direct `Store` handle, Codex included. The sink is bounded in both modes: in standard mode it waits so no event is dropped and no session ends; in contained mode exhaustion goes to `TerminationCause`. No sequence-number callback is needed because the core reads its own sequence before requesting history. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. Launches come from the `IF-01` launcher seam wired by `MOD-10`, never from `HarnessInstalls` | `DEL-02-01` | free | proposed |
| IF-17 | MOD-10 | cross-repository | Crate `chirality-engine`: plain constructors `chirality_engine::new` and `start`, and re-export of `IF-03` | A desktop application gets a complete engine from one crate at one revision. The constructors are plain functions | `DEL-02-01` | versioned | proposed |
| IF-01 (target) | MOD-01 | cross-repository | `probe`, `Anchor`, sealed `SupervisedChild` launcher seam (test double behind Cargo feature verified off in release builds), optional host launch wrapper, and pre-spawn canonical inode path | Nothing runs before its digest is checked, and the file hashed is the file run, also inside a wrapper. On macOS `/.vol/<dev>/<ino>` runs the held inode and a deny-by-default profile allows its canonical path; the wrapper binary is trusted by the host outside the digest claim. Where a platform cannot establish this, launch fails with a typed error. One supervisor ends the process group before reaping the child on Stop and on spontaneous death, and nothing else waits on the child. A turn-level Stop on the shared Codex app-server leaves other threads running | `DEL-03-03`, `DEL-03-04` | versioned | exists (evolving) |
| IF-03 (target) | MOD-02 | cross-repository | Public Rust API and generated TypeScript bindings, including single operation declaration, capability flags, harness-neutral access type, `0..N` tool namespaces and external-server auth callback | Typed at every boundary with no hand-built JSON. Bindings equal a fresh `npm run bindings`. After `DEL-02-05`, the API names no harness-specific behaviour beyond what a capability flag declares (keeping `Harness` and `Harness::ALL`) | `DEL-02-01`, `DEL-02-03`, `DEL-02-05`, `DEL-03-01`, `DEL-05-01`–`03`, `DEL-07-01` | versioned | exists (evolving) |
| IF-06 (target) | MOD-02 | process | `chirality` namespace (`assign`, `message`, `threads`, `read`, `close`) on every harness | An assigned thread never starts above its assigner's access (starting only at a demonstrated subset of assigner grants or refusing with no child started) and rises only through the harness's own request. A nested `assign` from an identified subagent is refused. No transcript is stored | `DEL-04-04`, `DEL-02-04` | free | exists |
| IF-10 (target) | MOD-07 | process | `mcp::Bridge`: loopback stateless MCP per Codex app-server or native session, `0..N` namespaces, per-caller `begin` (`TurnLease`), `deactivate`, `close`, `start_raw` | Loopback only; bearer private, compared in constant time, kept out of formatting, logs and engine persistence; a persisted supplier bearer grants nothing after close. Discovery allowed before first prompt; endpoint lives as long as its supplier process or session. Shared-process endpoints resolve caller from `_meta.threadId` and refuse missing/unknown callers (never falling back); session-bound endpoints use session lease and attribute unidentified subagents to parent. Calls refused after Stop (including late bodies crossing into the next turn). Typed thread, turn and project on every call; raw arguments kept as sent. Request-ID reuse refused per `(caller, server, id)`. Encoding buffers bounded with stated reservation; contained refusals reach `TerminationCause`. Revocation drops pending bridge handler futures so `close` returns promptly once every bridge-held future is dropped, while separately admitted application domain work retains custody and finishes independently | `DEL-05-01`, `DEL-05-02`, `DEL-06-01` | versioned | exists (provider moves from `MOD-02`) |
| IF-07 (target) | MOD-04 | cross-repository | One `engine:<method>` command per IPC-callable operation, event channel with marks, `allow-engine` permission set | Registered Tauri commands, `COMMANDS`, `engine.toml` permission set and interface client command list are generated from the single operation declaration in `IF-03`, with nothing kept by hand | `DEL-07-01` | versioned | exists (evolving) |

## 5. Current allocation for the eight comparisons

The [accepted decomposition](https://github.com/sgttomas/chirality-engine/tree/e56638bd99a174546931b784157836cbda6dc78c/execution/_Decomposition)
integrated at `e56638bd99a174546931b784157836cbda6dc78c` carries forward
the product structure and Interface Register in §§1–2 by reference from
`d55b5d3b51d7e2e381c4edc24d0d4b0011f95837`. [PR #107](https://github.com/sgttomas/chirality-engine/pull/107)
records Group 3 acceptance at `f7669afe6ad5fb8502bfd17d4c1195cbe8e15d6a`.
The working document's pending language and 2026-12-13 results describe
that examined version. [Setup PR #108](https://github.com/sgttomas/chirality-engine/pull/108)
reconciles the 78 scope and eight objective references missing from 20
inherited scope headers at that point. The seven registration handoffs
below now have local declarations.

All eight Deliverables land outside product Modules, in
`crates/engine/src/testkit`. PKG-04 compares supplier capabilities.
PKG-08 covers shared attention and continuity. PKG-09 covers application
operations and controls. No Module, dependency, Interface, stewardship or
consequence classification changes. No product Module is contended.

| Deliverable | Phase | Product landing | Test responsibility |
|---|---|---|---|
| DEL-08-02 | 7 | none | Indication and return, including the first end-to-end exchange |
| DEL-04-06 | 7 | none | Declared and observed fork behavior |
| DEL-08-01 | 7 | none | Saved inputs, changed sources and fresh handoff |
| DEL-08-03 | 8 | none | Incoming question admission and withheld delivery |
| DEL-09-01 | 8 | none | Reusable connection, read substitution and independent controls |
| DEL-09-02 | 9 | none | Conditional action and observed effects |
| DEL-09-03 | 10 | none | Admitted work, cancellation and recovery |
| DEL-09-04 | 10 | none | Three controls under the host's authority |

Only `crates/engine/src/testkit/mod.rs` is shared for authorship.
Preparation may overlap when functional inputs permit. The integration
owner serializes the registration edit and integration in this order.

- Registration order: DEL-08-02 > DEL-04-06 > DEL-08-01 > DEL-08-03 > DEL-09-01 > DEL-09-02 > DEL-09-03 > DEL-09-04

Each author preserves earlier registrations, checks discovery and writes
the case in its own files. A change to an earlier helper requires coordination
with its author and rerunning the affected cases and dependents. Exercise
the whole set together after the last addition. Captured frames remain
read-only. Synthetic work samples belong to the cases. No generated or
shipped output, manifest or gate change is allocated.

The [examinations and objective carriers](_Decomposition/DECOMPOSITION.md#examination-and-integrated-path)
distinguish what a host can observe from what the test driver knows.
The first exchange uses a host-bound indication, public send, a leased
bridge call and a return to the same work. It needs no incoming channel.
Keep IF-14, the four contained-host choices and OQ-006 through OQ-012
intact. A comparison can expose a limitation without resolving it.

### Preserved work

The 26 earlier Deliverables retain their scopes, phases and handoffs.
The [ledger](_Decomposition/ScopeLedger.csv) and local scope references
identify evidence for the current PRD. These links do not extend the
original acceptance criteria. Separately from the 86 omissions, setup
adds one reciprocal evidence link for SOW-045 in the current ledger,
[Deliverables register](_Decomposition/Deliverables.csv) and DEL-04-02
scope header. DEL-04-01 still covers Codex recordings. DEL-04-02 covers
shared conformance and native recordings, distinguishing replay from
steps requiring owner sign-in. The [original registers](https://github.com/sgttomas/chirality-engine/tree/696115f0a60c3f1bb3e2b3d27bfd6d127ffe66ca/execution/_Decomposition)
and the numbered v0.5.0 reference in the decomposition retain the basis
of the earlier local scopes.

## 6. Conditional turn admission

DEL-02-06 (PKG-02) follows the eight comparisons at `efe1790`. One
change carries the operation through the following existing boundaries.

| Module | Allocation for DEL-02-06 |
| --- | --- |
| MOD-02 | IF-03 defines conditional admission and its result. Reserve the existing conversation against competing starts and waiting deliveries. Use IF-13 for the actual turn identity. |
| MOD-09 | Implement the admission condition through the standard adapters with their existing settings and launch policies. Preserve ordinary send and supplier-initiated activity. |
| MOD-10 | Re-export through IF-17. Exercise the assembled paths with independent host examples outside product code. |
| MOD-04 | Generate the IF-07 command and permission from the single operation declaration. Exercise real IPC. |
| MOD-05 | Carry the typed operation in IF-08 and exercise a consumer. Leave the ordinary composer on send. |

No new Module, Interface, dependency or change of stewardship is required.
One owner integrates the change after the existing work in each Module.
Update the live Interface descriptions when the operation lands. Check
IF-10 attribution against the accepted turn without changing the bridge,
and preserve IF-14. Host examples own their distinct work, grants and
withdrawal decisions. Their test fixtures remain outside the product.
