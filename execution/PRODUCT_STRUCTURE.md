# chirality-engine — Product Structure, Interface Register and Allocation

**Standing: Ratified** under the accepted `v0.5.0` decomposition
(`execution/_Decomposition/DECOMPOSITION.md`, commit `71cca8f`, PR #47).
Method: `workflows/software-decomp` and `workflows/project-setup` of
`sgttomas/chirality-library` at commit
`b5304652a084a574d69338180e8d8aaefe6e823c`.

The live tables in §§1–2 describe the Modules and Interfaces that exist in the
tracked tree today (`MOD-01`–`MOD-10`, `IF-01`–`IF-13`, `IF-15`–`IF-17`) so
that `.github/scripts/boundary-check.mjs` validates real tracked files and
definer paths. Staged exceptions and the proposed Interface `IF-14` with the
full target `MustHold` contracts are carried in §4 below (outside the tables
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
- `Locations`: space-separated path tokens, or `-` for no code in this
  repository. A token whose text starts with `!` is an exclusion. A Module's
  included tokens are directory roots. An exclusion may name a directory, a
  file or a glob, so that a few unshipped files are set outside without
  listing the Module file by file. A tracked file belongs to a Module when an
  included token matches it and no exclusion of that Module does.
- *Outside the product partition.* Each `Root` is one path token, or the
  literal `(top-level files)`, which matches every file at the repository
  root. A tracked file is outside the product when a `Root` matches it.
- *One home.* Every exclusion appears verbatim as a `Root` of the outside
  table or as an included token of another Module, and every tracked file
  matches exactly one Module or exactly one outside `Root`. Tests, build and
  CI configuration are outside unless shipped. `packages/ui` ships what
  `npm pack` packs, so its unpacked files are excluded. A crate is taken by git
  revision with its whole source, so Rust unit tests beside their code
  (`*_tests.rs`, `tests.rs`) stay in that code's Module; test-only
  directories and fixtures are outside.
- *Recorded departures.* Each row excuses a product dependency from `From` to
  `To` made in the file `Path` (one path token naming a file), and nothing
  else.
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

| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Locations | Notes |
|---|---|---|---|---|---|---|---|---|---|---|
| MOD-06 | Harness runtimes | Runs the agent: Codex app-server, Claude Code and Antigravity, each owned by another project | Their insides; the product sees their wire, command line, stored history and release channels at each Tested Version | PKG-04 | - | Separate processes | external | yes | - | `PKG-04` answers for Tested Versions and changing them. Recorded wire is in `crates/engine/fixtures` and `crates/embedded/fixtures` |
| MOD-01 | Embedded Containment & Anchor | Runs one contained Codex thread over an application's own transport with bounded memory, and verifies and launches any harness executable by the file it hashed, as a sealed supervised child in a process group of its own | Codex wire framing and classification, memory budget arithmetic, per-platform executable anchoring (descriptor, inode, Windows handle and Job Object), the launcher seam, process-group start, cleanup and reaping | PKG-03 | MOD-06 | Rust library (embedded host) | exists | yes | `crates/anchor` `crates/embedded` `!crates/embedded/tests` `!crates/embedded/fixtures` | Crates `chirality-engine-anchor` (verified launch and its supervisor; nothing specific to a harness) and `chirality-engine-embedded` (the Codex contained engine, re-exported as `chirality_engine::embedded`). `DEL-06-01` removes the Codex contained engine |
| MOD-02 | Engine Core | Exposes projects, threads, turns, the numbered events and snapshot, workflows and the person's part through one typed Rust API, and reaches each harness only through the harness ports | The store and its event numbering, the one order of every adapter's changes (the bounded event sink), thread ownership, the routing index of every harness's threads, project and workflow files | PKG-02 | - | Rust library (host process) | exists | yes | `crates/core` | Crate `chirality-engine-core`. Depends on no adapter, tool-plane, install or assembly crate, nor on any application or UI framework; its `Store` is crate-private. Defines `IF-03` and `IF-13` |
| MOD-07 | MCP Tool Plane | Serves an application's tool namespaces to one supplier process or session over loopback stateless Streamable HTTP MCP, admitting each call only under its caller's own turn lease | MCP protocol handling, the bearer, per-caller leases and caller attribution (shared-process and session-bound endpoints), the bounds and the encoding reservation, request-ID reuse per caller | PKG-05 | MOD-02 | Rust library (loopback listener) | exists | yes | `crates/mcp` `!crates/mcp/tests` | Crate `chirality-engine-mcp`, re-exported as `chirality_engine::mcp` by `MOD-10` and as `chirality_engine_adapters::mcp` by `MOD-09`. Depends only on `crates/core` among workspace crates, and nothing it depends on reaches it (its `graph_tests`). Defines `IF-10` |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports | Each supplier's wire: the Codex app-server protocol, session, restart and account (`src/codex`), Claude Code and Antigravity sessions (`src/harness`), the frame transport seam (`src/frames.rs`), each supplier's tool-plane endpoint and its leases (one shared-process endpoint per Codex app-server, `src/codex/plane.rs`; one session-bound endpoint per native session), and what an adapter needs of its installation and launch (`src/installed.rs`) | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07 | Rust library (host process) | exists | yes | `crates/adapters` `!crates/adapters/src/assignment` `!crates/adapters/tests` | Crate `chirality-engine-adapters`. No managed-install, download or archive code: the assembly gives it install state through `IF-13` and launches through the `IF-01` launcher seam. `src/lib.rs` declares `MOD-03`'s module, which no `MOD-09` file otherwise names; the Codex adapter reaches `MOD-03` only through `IF-05`. Internals the engine's tests reach sit behind its Cargo feature `testkit`, which a release build refuses |
| MOD-03 | Thread Assignment | Gives every Codex thread the engine starts the `chirality` tools by which one thread assigns work to another, messages, reads and closes it | Delivery of briefs, messages and reports between threads; read cursors; the access-level ceiling of an assigned thread | PKG-02 | MOD-02, MOD-09 | Rust submodule (host process) | retiring | yes | `crates/adapters/src/assignment` | Module `assignment` of crate `chirality-engine-adapters`, beside the Codex adapter. It reads the Codex adapter's own state (`CodexStore`) and reaches `MOD-02` only through `IF-03`. Wired into the Codex adapter through `IF-05` once, in `MOD-10`. `DEL-02-04` removes it into `MOD-02` |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder | The shared folder, release channels, download, checksum and version probe, staging and promotion, roll back, pruning and leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library (host process) | exists | yes | `crates/install` `!crates/install/src/testkit` | Crate `chirality-engine-install`. Provides `IF-04` and implements `IF-13` `HarnessInstalls` (`InstallsPort`); opens every staged and active executable through `IF-01` `Anchor` and launches nothing. Depends only on `crates/anchor` and `crates/core` among workspace crates, and no adapter depends on it. Internals the engine's tests reach, and release channels read over loopback HTTP, sit behind its Cargo feature `testkit`, which a release build refuses |
| MOD-10 | Desktop Assembly | Wires the core, the managed installs and each harness's adapter into one engine for desktop applications, and composes the launcher seam the adapters use from the managed installs and `Anchor` | Which adapters and install provider a desktop engine has, and how a managed (leased) or `path_override` (unleased) launch is composed | PKG-02 | MOD-01, MOD-02, MOD-03, MOD-06, MOD-07, MOD-08, MOD-09 | Rust library (host process) | exists | yes | `crates/engine` `!crates/engine/src/testkit` `!crates/engine/fixtures` | Crate `chirality-engine`: `chirality_engine::new` and `start`, re-exporting `IF-03`, `mcp` (`IF-10`) and `embedded` (`IF-02`); defines `IF-17`. Holds no install code: it gives the adapters `MOD-08`'s install state and composes their launches (`src/managed.rs`). Its dependency on `MOD-03` is staged for phases 2–3 (the one wiring of `IF-05`) and ends with `DEL-02-04`. `src/protocol` keeps the Codex protocol schema at its Tested Version, which the testkit checks against |
| MOD-04 | Tauri IPC Adapter | Carries every engine method across the Tauri IPC boundary as an `engine:<method>` command, forwards events to the webview with marks, and makes and shuts down the engine with the app | The Tauri command registry, ACL permission set, event forwarding and app lifecycle hooks | PKG-07 | MOD-10 | Rust / Tauri desktop host | exists | yes | `crates/tauri` `!crates/tauri/tests` | Crate `chirality-engine-tauri`. Makes its engine with `chirality_engine::new` (`IF-17`); its source names only `IF-03` and `IF-17` |
| MOD-05 | Interface Package (`@chirality/engine-ui`) | Gives applications the engine client, generated types, the engine half of the state and the interface parts, and the standard layout composed from them | Host transport (Tauri invoke/listen, recorded engine data), state reduction from numbered events, the parts' layout and styles | PKG-07 | MOD-02, MOD-04 | TypeScript / React webview | exists | no | `packages/ui` `!packages/ui/scripts` `!packages/ui/package-lock.json` `!packages/ui/tsconfig.json` `!packages/ui/vite.config.ts` `!packages/ui/src/test-setup.ts` `!packages/ui/src/testing/overlap-data` `!packages/ui/src/**/*.test.ts` `!packages/ui/src/**/*.test.tsx` `!packages/ui/src/**/*.test-helpers.ts` | Its files are what `npm pack` packs. Generated `packages/ui/src/engine/bindings` and its barrel `packages/ui/src/engine/types.ts` (`IF-03`) and `packages/ui/src/engine/commands.ts` (`IF-07`) are routed by their Interface rows and the zero-drift check. `src/fake` and `src/testing` ship as package exports, so they are product |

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
| `crates/embedded/tests` | Integration tests of `MOD-01` |
| `crates/mcp/tests` | Integration tests of `MOD-07`: its encoding within the stated reservation, under a counting allocator |
| `crates/adapters/tests` | Integration tests of `MOD-09`: the allocation baseline of one recorded turn, under a counting allocator |
| `crates/embedded/fixtures` | Recorded Codex wire for `MOD-01` tests |
| `crates/install/src/testkit` | Test-only helpers (`testkit` feature) that the tests of `MOD-08` and `MOD-10` set up shared folders with |
| `crates/engine/src/testkit` | Test-only harness (`#[cfg(test)]`) for the assembled engine: `MOD-02`, `MOD-03`, `MOD-09` and `MOD-10` |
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
| IF-11 | MOD-06 | process | Antigravity `agy acp`: the Agent Client Protocol over stdio | The engine speaks only what the Tested Version offers | `external:agy-1.5.22` | in step | exists | Observed at `1.5.22` in decomposition probes; `DEL-03-01` records Tested and Minimum Versions in `docs/harnesses.md` §Reference versions |
| IF-12 | MOD-06 | process | Claude Code `claude`: the streaming CLI's JSON stream over stdio | The engine speaks only what the Tested Version offers | `external:claude-code-2.1.337` | in step | exists | Observed at `2.1.337` in decomposition probes; `DEL-03-01` records Tested and Minimum Versions in `docs/harnesses.md` §Reference versions |
| IF-15 | MOD-06 | stored format | Claude Code's project-keyed JSONL session history under the supplier's profile | The engine reads it and never writes it. The layout read is the one at the Tested Version | `external:claude-code-2.1.337` | in step | exists | Read by the Claude Code adapter |
| IF-16 | MOD-06 | network | Each supplier's official release channel: release manifest, download, published digest, and the installed binary's `--version` output | A release is accepted only when its digest matches the channel's and its version probe answers the expected version | `docs/harnesses.md` §Release channels | in step | exists | Read by `MOD-08` |
| IF-01 | MOD-01 | cross-repository | `probe`, `Anchor` and the launcher seam: digest an executable, then run exactly the file that was hashed. `Anchor::spawn` is the one way to launch and returns a sealed `SupervisedChild`, the supplier's pipes and a `Stop`, which nothing else constructs. A launch may name a host launch wrapper (`SpawnSpec::wrapper`, a `Wrapper`), and `Anchor::canonical_path` gives, before spawn, the one path a deny-by-default sandbox profile must allow. A test double (`SupervisedChild::double`) sits behind the Cargo feature `test-double`, which a release build refuses to compile with | Nothing runs before its digest is checked; launch goes through the held descriptor or inode (Unix) or a handle that refuses writers, `.exe` only, with the child assigned to a kill-on-close Job Object before it resumes (Windows), never a path looked up again; where a platform cannot establish this, the launch fails with a typed error. A wrapped launch runs the wrapper with its arguments, then the held-file name (on macOS `/.vol/<dev>/<ino>`, the held inode), then the supplier's arguments, never the original pathname, in the supplier's process group and environment; every other target refuses it with `NoHeldFileName` before any other check and before any process starts. The supervisor keeps the held file open until the child is reaped. `canonical_path` is `Changed` wherever `spawn` would be, and `HardLinked` for a file with more than one name, which has no one path a sandbox matches. The wrapper binary is trusted by the host and lies outside the digest claim. One supervisor starts each supplier in a process group of its own (its Job Object on Windows), ends that group while the supplier is still unreaped, on a requested Stop and when the supplier ends on its own, only then reaps it, and tells its end only once it holds nothing more of it; nothing else waits on, kills or reaps the child, and dropping every handle to a supplier stops it. A turn-level Stop on the shared Codex app-server asks nothing of the supervisor, so its other threads keep running. What the operating system does not allow: on Unix a process that has left the group (a session or a process group of its own) is not ended, a member still alive two seconds after it was killed is left to the system, and a supplier some other code in the process has already reaped is not touched again, nor is its group, by the supervisor or by a Stop (each asks first, without waiting, whether the supplier is still this process's own; a reap by other code between that and the signal after it is not seen) | `crates/anchor/src/lib.rs` | versioned | exists | Used by every harness launch in `MOD-09` and `MOD-10`, by `MOD-08`'s version probes, and by contained hosts at a pinned engine revision (`docs/embedding.md` step 3; `docs/PRD.md` §4 REQ-004, REQ-017, REQ-021). `DEL-03-04` added the host launch wrapper. Routed with: `crates/anchor/src` |
| IF-02 | MOD-01 | cross-repository | Embedded engine API: `EmbeddedEngine`, `EmbeddedLimits`, `EmbeddedPolicy`, `EmbeddedEvent`, `TerminationCause`, `RefusalReason`, `ItemActivity` | Memory stays within `max_bytes(&limits)`, reserved before `new` and never grown (2,515,968 bytes at SWBPIPE's limits), and `size_of::<EmbeddedEvent>() <= 128`; one terminal cause with fixed precedence, readable after close; no JSON for the host to parse again | `docs/embedding.md` | versioned | retiring | Consumed by applications that run Codex themselves, at a pinned engine revision. `DEL-06-01` removes it and replaces it with `IF-14` |
| IF-03 | MOD-02 | cross-repository | Public Rust API (`Engine`, `EngineConfig`, `HarnessesConfig`, `AppTools`, `Harness` and `Harness::ALL`, `Snapshot`, `Event`, `Numbered` and their types) and the `ts-rs` TypeScript bindings generated from it | Typed at every boundary, no hand-built JSON; the bindings in `packages/ui/src/engine/bindings` and their barrel `packages/ui/src/engine/types.ts` equal a fresh `npm run bindings` | `crates/core/src/lib.rs` | versioned | exists | The core's crate root defines `Engine` and re-exports the API types; `MOD-10` re-exports them (`IF-17`, `docs/PRD.md` §4). Versioned by engine revision; applications pin one revision for engine, adapter and package together. Routed with: `crates/core/src/api.rs` `crates/core/src/api` `packages/ui/src/engine/bindings` `packages/ui/src/engine/types.ts` |
| IF-13 | MOD-02 | extension point | Harness ports: `HarnessAdapter` (open, prompt, steer, interrupt, fork, revert, rename, close, history, answer, mark read, options, project lifecycle with the threads the core recorded, account, apply update, shutdown, declared capabilities, access ceiling and an assigned thread opened within it, subagent caller) and `HarnessInstalls` (install state and lifecycle operations only), with the typed, bounded event sink (`EventSink`, `Gate`, `Update`, `SinkMode`) and thread ownership (`owner`) | The core reaches a harness only through these ports. Adapters emit through the sink and hold no direct `Store` handle, Codex included. The sink is bounded in both modes: in standard mode it waits so no event is dropped and no session ends; in contained mode exhaustion is refused as `Exhausted`. No sequence-number callback is needed because the core reads its own sequence before requesting history. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. Launches come from the `IF-01` launcher seam wired by `MOD-10`, never from `HarnessInstalls` | `crates/core/src/ports.rs` | free | exists | `MOD-08` implements `HarnessInstalls`. `MOD-09`'s `Installed` extends it with what a running supplier reads to follow its active version, and its `Launcher` is the launcher seam; `MOD-10` implements both over `MOD-08`. Routed with: `crates/core/src/sink.rs` `crates/core/src/board.rs` `crates/core/src/assemble.rs` `crates/adapters/src/installed.rs` |
| IF-04 | MOD-08 | stored format | Managed harness shared folder: `<harness>/<version>/` (read-only, `.in-use`, `.verified.json`), `.staging-*/`, `active.json`, `.lock` | `active.json` changes only by atomic rename under `.lock`; a version is not pruned while its `.in-use` lease is held; a promoted release is read-only and, for Codex, every file matches `.verified.json` before launch | `docs/harnesses.md` §The shared folder | frozen | exists | Shared by every Chirality application of the user, possibly at different engine revisions; a layout change needs a versioning decision first (`docs/PRD.md` §4 REQ-003) |
| IF-05 | MOD-09 | extension point | `EngineHooks` (reserved namespace, tool spec, item mapping, lifecycle notifications) and the reserved-namespace check on `AppTools` | The Codex adapter reaches `MOD-03` only through `EngineHooks`, wired once in `crates/engine/src/lib.rs`, and names `MOD-03` nowhere else; `MOD-03` reaches `MOD-02` only through `IF-03`; an application's tools cannot take the reserved namespace | `crates/adapters/src/hooks.rs` | free | retiring | `DEL-02-04` removes it. Routed with: `crates/adapters/src/codex/tools.rs` |
| IF-10 | MOD-07 | process | `chirality_engine::mcp::Bridge`: a loopback MCP Streamable HTTP endpoint per supplier process (Codex app-server, `Attribution::SharedProcess`) or native session (Claude Code, Antigravity, `Attribution::SessionBound`), serving `0..N` application namespaces each as its own MCP server at `/mcp/<namespace>`, with per-caller `begin` (a `TurnLease` carrying thread, turn and project), `deactivate`, `close`, `start_raw` and the stated `Limits` | The listener is loopback only. The bearer is private to the one endpoint, compared in constant time, and omitted from formatting and serialization. Discovery is allowed before the first prompt. Each call is admitted only under its caller's own active lease: a shared-process endpoint resolves the caller from `_meta.threadId` and refuses a missing or unknown one, or one whose lease is inactive, never falling back to another thread; a session-bound endpoint takes thread, turn and project from its session's lease and attributes an unidentified subagent call to that thread. A request whose headers arrived before a lease was begun is not admitted under it, so a body held past Stop is refused in the thread's next turn. Request-ID reuse is refused per `(caller, id)`. Every admitted call carries typed thread, turn and project and its raw arguments as sent. Payloads, concurrent calls (endpoint-wide) and call time are bounded. The encoding holds at most `Limits::encoding_reservation` = `CONNECTIONS` (32) × (`CONNECTION_BYTES` (64 KiB) + `body_bytes` (`argument_bytes` + 64 KiB) + `argument_bytes` + max(`response_bytes`, `LIST_BYTES` (1 MiB + 2 KiB))), each request within `request_reservation`. Revocation (a lease dropped, `deactivate`, `close`) refuses new calls and drops pending bridge handler futures; `close` returns once every connection and handler future has been dropped, and work the application spawned keeps its own custody. The endpoint lives as long as its supplier process or session | `crates/mcp/src/lib.rs` | versioned | exists | Used by every adapter (`MOD-09`), and public for hosts that launch a supplier themselves, re-exported by `MOD-10` (`docs/PRD.md` §3 layer 2; `docs/harnesses.md` §Application tools). Codex threads reach the shared-process endpoint through `config.mcp_servers` on start, resume and fork; `DEL-06-01` reports contained refusals. Routed with: `crates/mcp/src` `crates/adapters/src/codex/plane.rs` |
| IF-17 | MOD-10 | cross-repository | Crate `chirality-engine`: the plain constructors `chirality_engine::new` and `start` (each taking `EngineConfig`), and the re-export of `IF-03` | A desktop application gets a complete engine from one crate at one revision. The constructors are plain functions | `crates/engine/src/lib.rs` | versioned | exists | Replaces `Engine::new` and `Engine::new_with_native_options`; `MOD-04` builds its engine through them |
| IF-06 | MOD-03 | process | `chirality` tool namespace given to the agent: `assign`, `message`, `threads`, `read`, `close` | An assigned thread never starts above the assigner's access level; a higher level is reached only through the harness's own permission request to the person | `docs/assignment.md` | free | exists | Recorded in `crates/engine/fixtures/codex/assignment*.ndjson`. Provider moves to `MOD-02` across all harnesses in `DEL-02-04` |
| IF-07 | MOD-04 | cross-repository | Tauri IPC: one `engine:<method>` command per IPC-callable engine operation (26; `Engine::subscribe` is served by the event channel instead), the event channel with marks, the `allow-engine` permission set | The commands in `crates/tauri/src/commands.rs`, `COMMANDS` in `crates/tauri/src/lib.rs`, the ACL in `crates/tauri/permissions/engine.toml` and `packages/ui/src/engine/commands.ts` name the same set, one to one | `crates/tauri/src/commands.rs` | versioned | exists | Applications copy `engine.toml` into their own manifest. `DEL-07-01` generates these four lists from one declaration in `IF-03`. Routed with: `crates/tauri/src/lib.rs` `crates/tauri/permissions/engine.toml` `packages/ui/src/engine/commands.ts` |
| IF-08 | MOD-05 | cross-repository | `@chirality/engine-ui` exports: `.` (`EngineClient`, `Store`, `StandardLayout`, `ItemView`, `Panel`, `FirstUse`, `Harnesses` and the other parts), `./tauri`, `./fake`, `./testing`, `./tokens.css`, `./page.css`, `./LICENSE-IBM-Plex-OFL.txt` | Packs and builds in a clean consumer (`npm run consumer`); the parts use nothing the engine does not expose; the packed package holds no tests | `packages/ui/package.json` | versioned | exists | Consumed by `#<revision>::path:packages/ui` (`docs/PRD.md` §4 REQ-019). Routed with: `packages/ui/src/index.ts` |

The proposed `v0.5.0` Interface `IF-14` (Contained session contract in
`MOD-09`, replacing `IF-02`) and the full ratified target `MustHold` contracts
are carried in §4 below (mirroring `execution/_Decomposition/DECOMPOSITION.md`
§12); `IF-14` enters this live register in `DEL-06-01`, which creates its
defining file.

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
| DEL-04-05 | PKG-04 | Subagent Visibility and Fork on Claude Code and Antigravity | M | 4 | MOD-09 changes; MOD-05 changes (replay data) |
| DEL-05-01 | PKG-05 | Tool Plane Module and Per-Caller Leases | M | 3 | MOD-07 adds (carves `crates/mcp` out of `crates/adapters`; defines the IF-10 changes); MOD-02 changes (IF-03 namespaces, project on calls); MOD-09 changes (endpoint per app-server or session); MOD-05 changes (generated bindings) |
| DEL-05-02 | PKG-05 | Codex on the Tool Plane | M | 3 | MOD-02 changes (IF-03 `AppTool` per-tool approval field; IF-13 per-tool pre-approval capability); MOD-09 changes (Codex and Claude Code MCP wiring and per-tool approval; elicitation; removes application `dynamicTools`); MOD-07 changes (caller from `_meta`); MOD-05 changes (generated bindings; replay data; yes-or-no and number fields of a harness's form) |
| DEL-05-03 | PKG-05 | External MCP Servers | M | 3 | MOD-02 changes (IF-03 callback and capability flag); MOD-09 changes (wiring per adapter); MOD-05 changes (generated bindings) |
| DEL-06-01 | PKG-06 | Contained Mode Contract and Codex Contained Mode | L | 5 | MOD-09 changes (defines IF-14; `contained/`; Codex contained mode); MOD-07 changes (refusal reporting); MOD-01 removes (Codex contained engine, IF-02) |
| DEL-06-02 | PKG-06 | Contained Mode on Claude Code and Antigravity | M | 5 | MOD-09 changes |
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
  `DEL-05-03`, `DEL-02-04` and `DEL-07-01`. A change from outside `PKG-02` is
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
- **`MOD-03` — order.** `DEL-04-03`, then `DEL-02-04`. Until `DEL-02-04`, the
  assignment replays pass unchanged. The move in `DEL-04-03` is examined
  against `IF-06`.
- **`MOD-08` — order.** `DEL-04-01`, then `DEL-03-02`, then `DEL-03-01`. Each
  is examined against `IF-04`.
- **`MOD-10` — order.** `DEL-02-01`, then `DEL-03-02`, `DEL-02-05` and
  `DEL-02-04`.
- **`MOD-04` — order.** `DEL-02-01`, then `DEL-02-05`, then `DEL-07-01`.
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
| `packages/ui/src/engine/bindings`, `types.ts`, and `commands.ts` after DEL-07-01 | generated (inside `MOD-05`) | the `MOD-05` landings in Allocation | Regenerated by `npm run bindings`. The zero-drift check holds them. The coupled core also compares them with the pre-move bytes |
| Recorded supplier frames and Codex transcripts | reference data | DEL-04-01 captures Codex; DEL-04-02 captures all three; DEL-05-02 and DEL-06-01 recapture | Recapturing is a reference-data change named in that Deliverable. The coupled core must replay them unchanged |
| Conformance scenarios | authored | DEL-04-02 creates; later Deliverables add | One file per scenario. The runner reads the folder, so adding a scenario edits no shared file |
| `.github/scripts/safety-scan.mjs` (its floor of 16 core modules), its gate-attack test (`OBJ-003`), and `AGENTS.md` | authored | `PKG-02`, in a small pre-cut change ahead of `{DEL-02-01, DEL-04-03}` | A transitional path check enforces the same floor of 16 on `crates/engine/src/` while `crates/core/src/` does not exist, and on `crates/core/src/` once it does. The floor is never weakened, and the move never edits its own gate. `DEL-01-04` deletes the scanner once `MOD-03` has retired |
| `.github/scripts/*`, `.github/workflows/*` (including `thin-path.mjs` stage names) | authored | Module-carving Deliverables, DEL-01-04 (and completed `DEL-01-01`–`DEL-01-03`) | Each carving Deliverable keeps the present checks passing; the required job keeps the name `harness`. `DEL-01-04` replaces the parsers last, and moves `changed-lines.mjs`'s product-line classification (which imports `rust-modules.mjs`) onto native data first |
| `.github/scripts/product-structure.mjs` and this file | authored | setup; every Module-changing Deliverable | Table formats are the parser's input; a format change and its parser change land together. Each carving or Module-changing Deliverable corrects its Module's row, `Locations` and definer path in the change that makes them true (`AGENTS.md`), so CI never sees a `Location` that does not exist |
| The `bindings` script in `packages/ui/package.json` and its assertion in `checks.yml` | authored | DEL-02-01 | Both are retargeted together when the API types leave `crates/engine` |
| Thin path (`crates/tauri/tests/thin_path.rs`, `thin-path.mjs`) | authored | DEL-07-01 | Today it calls `Engine` directly with `tools: None`. `DEL-07-01` makes it start through Tauri IPC (`IF-07`) and observe an application tool call |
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
| SOW-004 | IN | Changed-line coverage and diff-scoped mutation testing of new product code | DEL-01-02 |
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
  `MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-03 (retiring) -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`
  with no recorded departure: the coupled core `{DEL-02-01, DEL-04-03}`
  established `MOD-02` (`crates/core`), `MOD-09` (`crates/adapters`) and
  `MOD-10` (`crates/engine` assembly), `DEL-03-02` carved `MOD-08`
  (`crates/install`), and `DEL-05-01` carved `MOD-07` (`crates/mcp`). Target `v0.5.0` order points inward
  through ports (`IF-13`):
  `MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-03 (retiring) -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`,
  with `DEL-02-04` retiring `MOD-03` and `IF-05`.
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
`MOD-06 -> MOD-01 -> MOD-02 -> MOD-07 -> MOD-09 -> MOD-03 (retiring) -> MOD-08 -> MOD-10 -> MOD-04 -> MOD-05`.

| TargetModule | Name | Responsibility | Hides | StewardPackageID | TargetDependsOn | Runtime | HighConsequence | TargetLocation | Carving Deliverable & Notes |
|---|---|---|---|---|---|---|---|---|---|
| MOD-07 | MCP Tool Plane | Serves tool namespaces to a supplier process over loopback stateless Streamable HTTP MCP, admitting each call only under its caller's turn lease | MCP protocol handling, the bearer, per-caller leases and attribution, bounds, request-ID reuse | PKG-05 | MOD-02 | Rust library (loopback listener) | yes | `crates/mcp` (`mcp` inside `crates/adapters` during phase 2) | `DEL-02-01` moves `mcp` into `crates/adapters` as interim home with no behaviour change; `DEL-05-01` carves `crates/mcp` |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports, in standard and contained mode | Each supplier's wire, the frame transport and replay seam, history loading, subagent projection, access mapping, contained mode (`contained/`) | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07 | Rust library | yes | `crates/adapters` (`codex/`, `claude/`, `antigravity/`, `contained/`) | Carved in `DEL-02-01` + `DEL-04-03`. Does not depend on `MOD-08`; contained hosts compile `MOD-09` without download/archive deps |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder, with Minimum and Tested Versions | The shared folder, release channels, checksum and version probe, staging and promotion, leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library | yes | `crates/install` | Carved in `DEL-03-02` behind `IF-13` `HarnessInstalls`; depends on `crates/anchor` from birth |
| MOD-10 | Desktop Assembly | Wires the core, managed installs and adapters into an engine for desktop applications, and implements the `IF-01` launcher seam from `MOD-08` and `MOD-01` for standard sessions | Which adapters and install provider a desktop engine has, and how a managed (leased) or `path_override` (unleased) launch is composed | PKG-02 | MOD-01, MOD-02, MOD-08, MOD-09 | Rust library (host process) | yes | `crates/engine` (crate `chirality-engine`) | Created in `DEL-02-01` with plain constructors `chirality_engine::new` and `start` and re-export of `IF-03` (`IF-17`); wires `MOD-03` through `IF-05` during phases 2–3 |

### Staged exceptions and second implementations

| From | To | Where | What | Ends with |
|---|---|---|---|---|
| MOD-10 | MOD-03 | `crates/engine/src/lib.rs` (assembly) | During phases 2–3 the assembly wires `assignment::Assignments` into the Codex adapter through `IF-05`, its one wiring (`IF-05` provider `MOD-09`). The edge is a Cargo dependency, so it is in `MOD-10`'s live `DependsOn` with this end recorded in its `Notes` | `DEL-02-04` removes `MOD-03`, `IF-05`, and the edge |

No temporary `pub` store module was needed in `crates/core`: `MOD-03` reads
the Codex adapter's own `CodexStore` beside it in `crates/adapters` and reaches
`MOD-02` only through `IF-03`, so the core's `Store` stays crate-private.

Second implementations kept on purpose until their end condition:

- **Codex `chirality` on `dynamicTools` (`MOD-03`, `IF-05`) beside application tools on MCP (after `DEL-05-02`):** parity held by `testkit::replay::assignment_access` and recorded assignment tests passing unchanged; ended by `DEL-02-04`.
- **`assignment/delivery.rs` beside `DEL-02-03`'s shared turn-delivery queue:** parity held by the same assignment replays; ended when `DEL-02-04` adopts the shared queue.
- **Codex contained engine (`crates/embedded`, `IF-02`) beside contained mode on the unified stack:** parity held by `crates/embedded/tests` passing unchanged; ended when `DEL-06-01` ports and passes the memory checks on the shared stack and deletes `crates/embedded`.

### Proposed Interfaces (`IF-13`, `IF-14`, `IF-17`) and Target `MustHold` Contracts

| TargetInterface | TargetProvider | Kind | Offers | Target `MustHold` | Defining / Evolving Deliverable | ChangeRule | TargetStanding |
|---|---|---|---|---|---|---|---|
| IF-13 | MOD-02 | extension point | Harness ports: `HarnessAdapter` (open, prompt, steer, interrupt, fork, close, history, supplier requests and answers, capability flags, access ceiling, subagent caller, standard or contained mode, typed event sink) and `HarnessInstalls` (install state and lifecycle operations only) | The core reaches a harness only through these ports. Adapters emit through the sink and hold no direct `Store` handle, Codex included. The sink is bounded in both modes: in standard mode it waits so no event is dropped and no session ends; in contained mode exhaustion goes to `TerminationCause`. No sequence-number callback is needed because the core reads its own sequence before requesting history. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. Launches come from the `IF-01` launcher seam wired by `MOD-10`, never from `HarnessInstalls` | `DEL-02-01` | free | proposed |
| IF-14 | MOD-09 | cross-repository | Contained session on any harness over the host's launch and `MOD-09`'s frame transport: limits, a computable memory bound, catalog policy, typed refusals and item classes, `TerminationCause`, and per-harness guarantees | Shares the types, `IF-13`, `IF-01`, `IF-10` and the adapters, and bypasses the desktop store, snapshot, numbered events and `chirality`. Memory is reserved at start and never grown; channels, the event sink and MCP encoding buffers count in it. The frame transport lets a host prescan frames. Anything outside the catalog ends the session, including an unavoidable supplier built-in when invoked, and a bridge refusal reaches the one cause owner. There is one terminal cause with fixed precedence so a host cause of higher priority still wins, readable after close. There are no external MCP servers. Per-harness guarantees state supplier facts such as Antigravity's `0o600` live-session database | `DEL-06-01` (`DEL-06-02` adds Claude Code & Antigravity) | versioned | proposed (replaces `IF-02`) |
| IF-17 | MOD-10 | cross-repository | Crate `chirality-engine`: plain constructors `chirality_engine::new` and `start`, and re-export of `IF-03` | A desktop application gets a complete engine from one crate at one revision. The constructors are plain functions | `DEL-02-01` | versioned | proposed |
| IF-01 (target) | MOD-01 | cross-repository | `probe`, `Anchor`, sealed `SupervisedChild` launcher seam (test double behind Cargo feature verified off in release builds), optional host launch wrapper, and pre-spawn canonical inode path | Nothing runs before its digest is checked, and the file hashed is the file run, also inside a wrapper. On macOS `/.vol/<dev>/<ino>` runs the held inode and a deny-by-default profile allows its canonical path; the wrapper binary is trusted by the host outside the digest claim. Where a platform cannot establish this, launch fails with a typed error. One supervisor ends the process group before reaping the child on Stop and on spontaneous death, and nothing else waits on the child. A turn-level Stop on the shared Codex app-server leaves other threads running | `DEL-03-03`, `DEL-03-04` | versioned | exists (evolving) |
| IF-03 (target) | MOD-02 | cross-repository | Public Rust API and generated TypeScript bindings, including single operation declaration, capability flags, harness-neutral access type, `0..N` tool namespaces and external-server auth callback | Typed at every boundary with no hand-built JSON. Bindings equal a fresh `npm run bindings`. After `DEL-02-05`, the API names no harness-specific behaviour beyond what a capability flag declares (keeping `Harness` and `Harness::ALL`) | `DEL-02-01`, `DEL-02-03`, `DEL-02-05`, `DEL-03-01`, `DEL-05-01`–`03`, `DEL-07-01` | versioned | exists (evolving) |
| IF-06 (target) | MOD-02 | process | `chirality` namespace (`assign`, `message`, `threads`, `read`, `close`) on every harness | An assigned thread never starts above its assigner's access (starting only at a demonstrated subset of assigner grants or refusing with no child started) and rises only through the harness's own request. A nested `assign` from an identified subagent is refused. No transcript is stored | `DEL-04-04`, `DEL-02-04` | free | exists (provider moves from `MOD-03`) |
| IF-10 (target) | MOD-07 | process | `mcp::Bridge`: loopback stateless MCP per Codex app-server or native session, `0..N` namespaces, per-caller `begin` (`TurnLease`), `deactivate`, `close`, `start_raw` | Loopback only; bearer private, compared in constant time, kept out of formatting, logs and engine persistence; a persisted supplier bearer grants nothing after close. Discovery allowed before first prompt; endpoint lives as long as its supplier process or session. Shared-process endpoints resolve caller from `_meta.threadId` and refuse missing/unknown callers (never falling back); session-bound endpoints use session lease and attribute unidentified subagents to parent. Calls refused after Stop (including late bodies crossing into the next turn). Typed thread, turn and project on every call; raw arguments kept as sent. Request-ID reuse refused per `(caller, id)`. Encoding buffers bounded with stated reservation; contained refusals reach `TerminationCause`. Revocation drops pending bridge handler futures so `close` returns promptly once every bridge-held future is dropped, while separately admitted application domain work retains custody and finishes independently | `DEL-05-01`, `DEL-05-02`, `DEL-06-01` | versioned | exists (provider moves from `MOD-02`) |
| IF-07 (target) | MOD-04 | cross-repository | One `engine:<method>` command per IPC-callable operation, event channel with marks, `allow-engine` permission set | Registered Tauri commands, `COMMANDS`, `engine.toml` permission set and interface client command list are generated from the single operation declaration in `IF-03`, with nothing kept by hand | `DEL-07-01` | versioned | exists (evolving) |

