# chirality-engine — Product Structure, Interface Register and Allocation

**Standing: Provisional (pilot Phase 0 — pending owner ratification upon return).**

The engine's existing product, from `v0.1.0` to `v0.4.0`, was built without a
decomposition. This file adds the three structure sections by the project's
own decision, in a proportionate form: the full Product Structure and
Interface Register for the product as it stands, and Allocation for the one
active Package, `PKG-01`, which builds the enabling foundation (the
verification gate) ahead of `v0.5.0`. Completed `v0.1`–`v0.4` work is not
backfilled into Packages or Deliverables. Adding these sections changes no
scope, Package or Deliverable. Method: `workflows/software-decomp` of
`sgttomas/chirality-library` at commit
`528191bd96dc9ad391357e3e07c79c6b0c342e30`.

## 1. Product Structure

### Reading the tables

- `DependsOn`: comma-separated `MOD-NN`, or `-` for none.
- `Locations`: space-separated, backticked, repository-relative directory
  roots. A root prefixed `!` is excluded from the Module. A tracked file
  belongs to a Module when it lies under one of its roots and under none of
  its exclusions. Every exclusion is itself a root of another Module or of
  the outside table below, so each tracked file has exactly one home: one
  Module, or outside the product. The outside row `(top-level files)` holds
  every file at the repository root. `-` means no code in this repository.
  Files at a crate or package root (`Cargo.toml`, `package.json`, config)
  belong to that root's Module. Tests kept beside the code they test
  (`*_tests.rs`, `tests.rs`, `*.test.ts(x)`) belong to that code's Module.
- `HighConsequence`: `yes` or `no`, at Module root. High consequence is judged
  by effect, as `AGENTS.md` lists: the Codex supplier pin or JSON-RPC
  wire/protocol handling; approvals, questions, access levels, or tool and
  subagent permission boundaries; persistence, turn-session lifecycle or
  embedded memory bounds; generated API and Tauri IPC contracts; managed
  release verification, locking or executable launch. The flag at Module root
  is the PR router's approximation of that list, accepted by the owner; an
  Interface file in a `no` Module (generated bindings, the IPC command list)
  is still routed by its Interface row.

### Modules, in dependency order

| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Locations | Notes |
|---|---|---|---|---|---|---|---|---|---|---|
| MOD-06 | Pinned harness runtimes | Runs the agent: Codex app-server at its pin, and the Antigravity and Claude Code runtimes, each owned by another project | Their insides; the product sees only their wire and command line at the pinned revision | TBD | - | Separate processes | external | yes | - | The Codex pin is `CODEX_MINIMUM` in `MOD-02`; recorded wire is in `crates/engine/fixtures` and `crates/embedded/fixtures`. Changing the pin is high-consequence and re-records transcripts |
| MOD-01 | Embedded Containment & Anchor | Runs one contained Codex thread over an application's own transport with bounded memory, and verifies and launches any harness executable by the file it hashed | Codex wire framing and classification, memory budget arithmetic, per-platform executable anchoring (descriptor, inode, Windows handle and Job Object) | TBD | MOD-06 | Rust library (embedded host) | exists | yes | `crates/embedded` `!crates/embedded/tests` `!crates/embedded/fixtures` | Crate `chirality-engine-embedded`, re-exported as `chirality_engine::embedded` |
| MOD-02 | Engine Core & Harness Runtime | Runs the harness chosen for each thread and exposes projects, threads, turns, events, workflows and the person's part through one typed Rust API; installs, verifies and launches managed harnesses | The Codex app-server protocol and process lifecycle, session and turn state, the snapshot and event numbering, native harness adapters, the MCP bridge, the managed-install shared folder and release channels | TBD | MOD-01, MOD-06 | Rust library (host process) | exists | yes | `crates/engine` `!crates/engine/src/assignment` `!crates/engine/src/testkit` `!crates/engine/fixtures` | Crate `chirality-engine`. `src/lib.rs` is the one wiring point onto `MOD-03` (departure below) |
| MOD-03 | Thread Assignment | Gives every Codex thread the engine starts the `chirality` tools by which one thread assigns work to another, messages, reads and closes it | Delivery of briefs, messages and reports between threads; read cursors; the access-level ceiling of an assigned thread | TBD | MOD-02 | Rust submodule (host process) | exists | yes | `crates/engine/src/assignment` | Private `mod assignment` of crate `chirality-engine`; plugs into `MOD-02` only through `IF-05`. Enforces that an assignment never raises access above the assigner's |
| MOD-04 | Tauri IPC Adapter | Carries every engine method across the Tauri IPC boundary as an `engine:<method>` command, forwards events to the webview with marks, and makes and shuts down the engine with the app | The Tauri command registry, ACL permission set, event forwarding and app lifecycle hooks | TBD | MOD-02, MOD-03 | Rust / Tauri desktop host | exists | yes | `crates/tauri` `!crates/tauri/tests` | Crate `chirality-engine-tauri`. Its Cargo dependency on `chirality-engine` links `MOD-03` in; its source names only `IF-03` |
| MOD-05 | Interface Package (`@chirality/engine-ui`) | Gives applications the engine client, generated types, the engine half of the state and the interface parts, and the standard layout composed from them | Host transport (Tauri invoke/listen, recorded engine data), state reduction from numbered events, the parts' layout and styles | TBD | MOD-02, MOD-04 | TypeScript / React webview | exists | no | `packages/ui` `!packages/ui/scripts` | Generated `packages/ui/src/engine/bindings` (`IF-03`) and `packages/ui/src/engine/commands.ts` (`IF-07`) are routed by their Interface rows and the zero-drift check. `src/fake` and `src/testing` ship as package exports, so they are product |

### Outside the product partition

| Root | What it is |
|---|---|
| (top-level files) | Root `*.md`, `LICENSE`, workspace `Cargo.toml` and `Cargo.lock` |
| `.github` | CI workflows and scripts |
| `docs` | Design documents |
| `execution` | This structure and Deliverable localities |
| `crates/embedded/tests` | Integration tests of `MOD-01` |
| `crates/embedded/fixtures` | Recorded Codex wire for `MOD-01` tests |
| `crates/engine/src/testkit` | Test-only harness (`#[cfg(test)]`) for `MOD-02` and `MOD-03` |
| `crates/engine/fixtures` | Recorded Codex transcripts for engine tests |
| `crates/tauri/tests` | Headless adapter tests of `MOD-04` |
| `packages/ui/scripts` | Bindings index and consumer-check scripts, not shipped |

### Recorded departures from dependency order

- `crates/engine/src/lib.rs` (`MOD-02`) constructs `assignment::Assignments`
  and hands it to the core as `EngineHooks`. This is the only place `MOD-02`
  names `MOD-03`. It is held by the core-layering check in
  `.github/scripts/safety-scan.mjs` and the `layering_tests` in `lib.rs`.

### Open issues

- **Steward Packages.** No Package stewards `MOD-01`–`MOD-06`: the product
  predates any decomposition, and `PKG-01` builds the gate, not the product.
  The owner names stewards when `v0.5.0`'s Packages are defined. Until then,
  stewardship is carried by review against each Interface's `MustHold`.

## 2. Interface Register

Grouped by provider. No consuming Deliverable is named.

| InterfaceID | ProviderModuleID | Kind | Offers | MustHold | DefinedBy | ChangeRule | Standing | Notes |
|---|---|---|---|---|---|---|---|---|
| IF-09 | MOD-06 | process | Codex app-server JSON-RPC over stdio; the Antigravity and Claude Code command lines | The engine speaks only what the pinned revision offers; transcripts recorded at the pin agree with it | Pinned Codex `0.171.0` (`codex app-server generate-json-schema`); each runtime's own CLI | in step | exists | A pin change is high-consequence and re-records transcripts |
| IF-01 | MOD-01 | in-process | `probe` and `Anchor`: digest an executable, then run exactly the file that was hashed | Nothing runs before its digest is checked; launch goes through the held descriptor or inode (Unix) or a handle that refuses writers, `.exe` only, with a leased child assigned to a kill-on-close Job Object before it resumes (Windows), never a path looked up again; where a platform cannot establish this, the launch fails with a typed error | `docs/embedding.md` (step 3); `SPEC.md` §Embedding under containment | free | exists | Used by every managed harness launch in `MOD-02` |
| IF-02 | MOD-01 | cross-repository | Embedded engine API: `EmbeddedEngine`, `EmbeddedLimits`, `EmbeddedPolicy`, `EmbeddedEvent`, `TerminationCause`, `RefusalReason`, `ItemActivity` | Memory stays within `max_bytes(&limits)`, reserved before `new` and never grown (2,515,968 bytes at SWBPIPE's limits), and `size_of::<EmbeddedEvent>() <= 128`; one terminal cause with fixed precedence, readable after close; no JSON for the host to parse again | `docs/embedding.md` | versioned | exists | Consumed by applications that run Codex themselves, at a pinned engine revision |
| IF-03 | MOD-02 | cross-repository | Public Rust API (`Engine`, `EngineConfig`, `HarnessesConfig`, `AppTools`, `Snapshot`, `Event`, `Numbered` and their types) and the `ts-rs` TypeScript bindings generated from it | Typed at every boundary, no hand-built JSON; the bindings in `packages/ui/src/engine/bindings` equal a fresh `npm run bindings` | `crates/engine/src/api.rs`, `crates/engine/src/api/`; `SPEC.md` §The engine | versioned | exists | Versioned by engine revision; applications pin one revision for engine, adapter and package together |
| IF-04 | MOD-02 | stored format | Managed harness shared folder: `<harness>/<version>/` (read-only, `.in-use`, `.verified.json`), `.staging-*/`, `active.json`, `.lock` | `active.json` changes only by atomic rename under `.lock`; a version in use holds an `.in-use` lease and is never pruned; a promoted release is read-only and, for Codex, every file matches `.verified.json` before launch | `docs/harnesses.md` §The shared folder | frozen | exists | Shared by every Chirality application of the user, possibly at different engine revisions; a layout change needs a versioning decision first |
| IF-05 | MOD-02 | extension point | `EngineHooks` (reserved namespace, tool spec, item mapping, lifecycle notifications) and the reserved-namespace check on `AppTools` | `MOD-02` never names `MOD-03` outside `src/lib.rs`; `MOD-03` reaches the core only through `EngineHooks`; an application's tools cannot take the reserved namespace | `crates/engine/src/hooks.rs`, `crates/engine/src/tools.rs` | free | exists | Held by the core-layering check |
| IF-06 | MOD-03 | process | `chirality` tool namespace given to the agent: `assign`, `message`, `threads`, `read`, `close` | An assigned thread never starts above the assigner's access level; a higher level is reached only through Codex's own permission request to the person | `SPEC.md` §Assignment between threads | free | exists | Recorded in `crates/engine/fixtures/codex/assignment*.ndjson` |
| IF-07 | MOD-04 | cross-repository | Tauri IPC: one `engine:<method>` command per engine method, the event channel with marks, the `allow-engine` permission set | The commands in `crates/tauri/src/commands.rs`, the ACL in `crates/tauri/permissions/engine.toml` and `packages/ui/src/engine/commands.ts` name the same set, one to one | `crates/tauri/src/commands.rs`, `crates/tauri/permissions/engine.toml` | versioned | exists | Applications copy `engine.toml` into their own manifest |
| IF-08 | MOD-05 | cross-repository | `@chirality/engine-ui` exports: `.` (`EngineClient`, `Store`, `StandardLayout`, `ItemView`, `Panel`, `FirstUse`, `Harnesses` and the other parts), `./tauri`, `./fake`, `./testing`, `./tokens.css`, `./page.css` | Packs and builds in a clean consumer (`npm run consumer`); the parts use nothing the engine does not expose; the packed package holds no tests | `packages/ui/package.json`, `packages/ui/src/index.ts`; `SPEC.md` §The parts an application builds on | versioned | exists | Consumed by `#<revision>::path:packages/ui` |

## 3. Allocation

### Package and Deliverables

`PKG-01` — **Verification Gate & Boundary Enforcement.** The checks that hold
the product's boundaries and acceptance criteria on every pull request, and
the evidence that they cannot be passed by weakening them. It is enabling
foundation: it builds the gate, not the product. Its three Deliverables are
worked in order.

| DeliverableID | Name | ContextEnvelope | Lands in |
|---|---|---|---|
| DEL-01-01 | Native Module/Dependency Boundary Check & Mechanical PR Diff Router | M | none |
| DEL-01-02 | Fast Purpose-Bound PR Gate, Coverage/Mutation & Failing-Main Disarm | M | none (test-only additions inside Module roots; see shared things) |
| DEL-01-03 | Adversarial Gate-Attack Regression Suite | M | none |

No Deliverable writes product code, so no Module is contended.

### PKG-01 scope and objectives

| ID | Status | Statement | Deliverable |
|---|---|---|---|
| SOW-001 | IN | A check that every tracked product file belongs to exactly one Module and that dependencies run in the order this file records | DEL-01-01 |
| SOW-002 | IN | A deterministic router that sorts each pull request into ordinary or targeted examination, with its reasons | DEL-01-01 |
| SOW-003 | IN | A fast required gate whose every step names what it holds | DEL-01-02 |
| SOW-004 | IN | Changed-line coverage and diff-scoped mutation testing of new product code | DEL-01-02 |
| SOW-005 | IN | A thin end-to-end path runner that emits a compact, commit-bound result | DEL-01-02 |
| SOW-006 | IN | Automatic disarming of armed pull requests when `main` fails | DEL-01-02 |
| SOW-007 | IN | A permanent regression suite showing each known gate attack fails mechanically | DEL-01-03 |
| SOW-008 | OUT | Live pinned harness tests in the pull request gate; they stay on nightly and release qualification | - |

| ObjectiveID | Statement |
|---|---|
| OBJ-001 | A boundary that can be checked is held by a check, not by prose |
| OBJ-002 | Every pull request is examined fast and in proportion to what it changes, by checks each of which names what it holds |
| OBJ-003 | The gate cannot be passed by weakening, skipping or hollowing out what it checks |

### Shared things outside the product structure

| Shared thing | Kind | Deliverables | Treatment |
|---|---|---|---|
| `.github/workflows/checks.yml`, `.github/workflows/nightly.yml`, `.github/scripts/*` | authored | DEL-01-01, DEL-01-02, DEL-01-03 | Serial order `DEL-01-01 -> DEL-01-02 -> DEL-01-03`; the required job keeps the name `harness` |
| `Cargo.toml`, crate `[dev-dependencies]`, `packages/ui/package.json` `devDependencies` | authored | DEL-01-02, DEL-01-03 | Same serial order |
| `Cargo.lock`, `packages/ui/package-lock.json` | generated | DEL-01-02, DEL-01-03 | Regenerated by Cargo and npm, never merged by hand |
| `packages/ui/src/engine/bindings` | generated | none in `PKG-01` | Regenerated by `npm run bindings`; DEL-01-02 checks it for drift |
| This file | authored | DEL-01-01 reads it | Its table formats are the parser's input; a format change and its parser change land together |

### Order and depth

- **Order.** `MOD-06 -> MOD-01 -> MOD-02 -> MOD-03 -> MOD-04 -> MOD-05` is a
  strict order with one recorded departure (`src/lib.rs`). `PKG-01` lands in
  no Module, so it changes nothing an earlier result relied on; its own order
  is serial because each Deliverable edits the same CI files and builds on the
  previous one's check (`DEL-01-03` attacks what `DEL-01-01` and `DEL-01-02`
  built). The gate is in place before `v0.5.0` work starts.
- **Depth.** `MOD-02` does many things: the Codex session, native harness
  adapters, the MCP bridge and managed installation. They could change
  independently and are a candidate to divide once `v0.5.0` defines its work.
  Dividing now would invent boundaries: `mcp` uses the API types
  re-exported at the crate root and `crate::tools`, and `harness` uses `mcp`, so `mcp` cannot leave without first
  moving the API into a crate of its own. `MOD-02`'s `yes` covers all of it,
  so the router sends every `MOD-02` change to targeted examination; a later
  split would narrow that.
