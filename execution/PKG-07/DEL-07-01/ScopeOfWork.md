---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-07-01
package_id: PKG-07
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-040, SOW-047, SOW-068]
package_objective_refs: [OBJ-010]
---

# Scope of Work — DEL-07-01 One Declaration of IPC Operations and IPC Thin Path

## Purpose and Objective Traceability

An application reaches the engine from its webview through Tauri IPC. The set
of operations it can call is named in the Tauri commands, their `COMMANDS`
list, the `allow-engine` permission set and the interface client. When each is
kept by hand, they drift, and an operation can exist on one side and be
missing or unpermitted on the other. This deliverable declares the
IPC-callable operations once, beside the engine's typed API, and produces
every other list from that declaration, so they cannot disagree. It also makes
the thin end-to-end path start through Tauri IPC and observe an application
tool call, so the path an application really uses is the one examined.

It serves SOW-040 and SOW-047 under OBJ-010
(`execution/_Decomposition/DECOMPOSITION.md` §4, §8, §14), grounded in
`docs/PRD.md` §4 (the Tauri adapter's one command per operation, one typed API
with generated types) and §7 (no hand-shaped data). It lands in
`MOD-02` (the operation declaration, part of IF-03), `MOD-04` (IF-07) and
`MOD-05` (generated bindings and client).

- **OUT-001** — One declaration of the IPC-callable engine operations in `MOD-02`, beside the public API, naming for each operation its method and its typed request and response.
- **OUT-002** — Outputs produced from that declaration and kept by no hand: the Tauri `engine:<method>` commands and `COMMANDS` in `MOD-04`, the `allow-engine` permission set in `crates/tauri/permissions/engine.toml`, and the interface client's command list and typed calls in `MOD-05` (`packages/ui/src/engine/commands.ts` and `EngineClient`).
- **OUT-003** — The thin end-to-end path started through Tauri IPC: an application composes `EngineClient`, a thread starts on a harness through the Tauri adapter, the agent calls one application tool over the tool plane during that turn, and the numbered events reach the interface's store.

## Deliverable Definition — Ontology

**Terms.**

- *IPC-callable operation.* An engine operation an application's webview calls through Tauri IPC as one `engine:<method>` command. `Engine::subscribe` is not one: the event channel serves it.
- *Operation declaration.* The one place in `MOD-02` that lists the IPC-callable operations with their typed requests and responses. It is part of IF-03.
- *Generated list.* Any of the four sets IF-07 names: the registered Tauri commands, `COMMANDS`, the `allow-engine` permission set, and the interface client's command list. Each is produced from the operation declaration and checked for zero drift.
- *Mark.* What the Tauri adapter attaches to each forwarded event, as IF-07 offers it.
- *Thin path.* The integrated path in `DECOMPOSITION.md` §14: `EngineClient` → Tauri IPC → engine → harness on recorded supplier frames → one application tool call over the tool plane → numbered events → the interface's store. `crates/tauri/tests/thin_path.rs` and `.github/scripts/thin-path.mjs` run it.
- *Synthetic operation.* A test-only operation added to the declaration alone, used to show that one addition reaches every generated list and is callable end to end.

**Boundary.**

- **CLM-001** — Which operations the engine offers, and their harness-neutral names and types, belong to `DEL-02-05` and to each Deliverable that adds an operation; this deliverable declares whatever operations the API has. The tool plane that carries the application tool call belongs to `DEL-05-01`, and Codex calling application tools over it to `DEL-05-02`. Capturing the recorded supplier frames the thin path replays belongs to `DEL-04-02` and, where a recapture is needed for an application tool call, to `DEL-05-02`. Replacing the JavaScript boundary parsers with native checks belongs to `DEL-01-04`. The interface parts for harness lifecycle and conversation belong to `DEL-07-02` and `DEL-07-03`. Copying `engine.toml` into its own Tauri manifest belongs to each application. `PKG-02` is the integration owner of the thin path.
- This deliverable adds no engine behaviour: it changes how the operations are declared and carried, not what they do.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — The IPC-callable engine operations are declared once, in `MOD-02` beside the public API, with each operation's method name and typed request and response.
- **REQ-002** — The registered Tauri commands, `COMMANDS`, the `allow-engine` permission set and the interface client's command list are each produced from the operation declaration. No command list, permission list or client list is kept by hand.
- **REQ-003** — Every declared operation is carried as exactly one `engine:<method>` command, no command exists that the declaration does not name, and the event channel carries every engine event with its mark.
- **REQ-004** — The interface client calls each operation with the request and response types generated from the engine's API; nothing crosses between engine and interface as hand-built JSON.
- **REQ-005** — Adding one operation to the declaration, and nothing else by hand, makes it callable end to end: through the typed `EngineClient`, its generated command, and the permission set an application copies.
- **REQ-006** — The thin path starts its thread through Tauri IPC rather than by calling the engine directly. During that turn the agent calls one application tool over the tool plane, and the numbered events, with their marks, reach the interface's store. It runs on recorded supplier frames, with no live model and no network. Which harness the thin path runs on is not fixed by this scope.
- **REQ-007** — Each generated output equals a fresh generation from the declaration, and the interface client's command list is regenerated by `npm run bindings` together with the API bindings.
- **REQ-008** — This deliverable shall perform no act owned by another deliverable: deciding which operations the API offers and their harness-neutral shape (`DEL-02-05`), the tool plane (`DEL-05-01`), Codex on the tool plane (`DEL-05-02`), capturing supplier frames (`DEL-04-02`), native boundary checks (`DEL-01-04`), and the lifecycle and conversation parts (`DEL-07-02`, `DEL-07-03`) are each cited to its owner in CLM-001.

### Acceptance criteria

- **AC-001** — At the delivering commit, the operation declaration matches the pre-change IPC-callable API set (or generates the callable API directly from the declaration so no existing operation can be omitted silently), the registered Tauri commands, `COMMANDS`, the permissions in `engine.toml` and the interface client's command list each equal the operation declaration's set, one to one, and `subscribe` appears in none of them.
- **AC-002** — Each generated output equals a fresh generation, and a hand edit to any one of them fails the zero-drift check.
- **AC-003** — A synthetic second operation added to the declaration alone is invoked end to end through the typed `EngineClient` with the `allow-engine` ACL grant in `engine.toml` and succeeds, and invoking that same registered synthetic operation without the ACL grant returns Tauri's permission-denied error.
- **AC-004** — The thin path, run with `--stage all`, starts its thread through Tauri IPC, observes one application tool call admitted during the turn, and the interface stage reduces the numbered events the adapter carried to the completed thread.
- **AC-005** — The delivering diff leaves no hand-kept command, permission or client list in `crates/tauri/src/commands.rs`, `crates/tauri/src/lib.rs`, `crates/tauri/permissions/engine.toml` or `packages/ui/src/engine/commands.ts`, and what IF-07 and IF-03 say `MustHold` holds at that commit.
- **AC-006** — The delivering diff performs none of the acts REQ-008 excludes.

## Production and Verification Method — Praxeology

**Method choices.**

- The declaration lives in `MOD-02`, because the operations are the engine's API and IF-03 already carries the types; `MOD-04` and `MOD-05` read it and hold no copy.
- The generated lists are regenerated, never merged by hand. The zero-drift check that holds the bindings holds them too.
- The mechanism that produces the Tauri commands and the permission set (a Rust macro, a build step, or the bindings export) is chosen in the work; whichever is chosen must leave one declaration and no hand-kept list.
- The synthetic operation exists only in tests and is absent from any release build.
- The thin path replays recorded frames in pull requests; it does not need a live supplier.

**How each criterion is examined.**

- **VER-001** — AC-001, comparison with a named reference plus executable check: compares the single operation declaration against the pre-change IPC-callable API set (unless the callable API itself is generated from the declaration) and observes the four generated sets against the declaration at the delivering commit, failing on any omitted existing operation or any member present in one list and absent in another; an implementation that drops an operation from the declaration and all four lists alike, or leaves a hand-added or missing command, fails it.
- **VER-002** — AC-002, comparison with a named reference: a fresh generation by `npm run bindings` in `packages/ui`; a committed output that differs from it, including a hand edit, fails.
- **VER-003** — AC-003, executable check: adds a synthetic operation only to the declaration and invokes that same registered operation over Tauri IPC both with the `allow-engine` ACL grant (observing the typed answer through `EngineClient`) and without the ACL grant (following `crates/tauri/tests/headless.rs`, asserting Tauri's permission-denied error); an implementation that needs a second hand edit, skips ACL registration, or leaves the command unguarded fails it.
- **VER-004** — AC-004, executable check: observes `node .github/scripts/thin-path.mjs --stage all` reporting each stage, the Tauri IPC start, the admitted application tool call and the reduced thread; a thin path that calls the engine directly or sees no tool call fails it.
- **VER-005** — AC-005, judgment by the independent reviewer of the delivering pull request: reads the diff for any list kept by hand and examines the change against IF-07's and IF-03's `MustHold`, running VER-001 and VER-003 themselves at the reviewed commit because the change is to a generated Tauri IPC contract.
- **VER-006** — AC-006, judgment by the independent reviewer of the delivering pull request: reads the diff against CLM-001 for any act REQ-008 excludes.

## Governing Values and Decisions — Axiology

- **AX-001** — *One declaration.* Better is fewer places that name the IPC operations by hand; the target is one. This is never bought by losing the typed request and response at the interface or by widening the permission set beyond the declared operations.
- **AX-002** — *Subtraction.* Better is less hand-kept code and fewer bespoke checks: once the lists are generated, a check that compared hand-kept lists is no longer needed. This is never bought by dropping the zero-drift check that holds the generated outputs.
- **AX-003** — *Examine the real path.* Better is a thin path closer to what an application runs: Tauri IPC in, an application tool call during the turn, numbered events out. This is never bought by needing a live model or network in a pull request.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-002 | SOW-040 SOW-047 OBJ-010 | REQ-001 REQ-002 REQ-003 | AC-001 | VER-001 | Declaration matches pre-change callable API (or generates it) and all four generated sets equal it, one to one, without `subscribe` |
| OUT-002 | SOW-047 OBJ-010 | REQ-002 REQ-007 | AC-002 | VER-002 | Committed outputs equal a fresh `npm run bindings`; a hand edit fails |
| OUT-001 | SOW-040 SOW-047 OBJ-010 | REQ-001 REQ-004 REQ-005 | AC-003 | VER-003 | Same registered synthetic operation succeeds with `allow-engine` and returns Tauri permission-denied without the ACL grant |
| OUT-003 | SOW-040 OBJ-010 | REQ-003 REQ-006 | AC-004 | VER-004 | `thin-path.mjs --stage all` output showing the IPC start, the application tool call and the reduced thread |
| OUT-002 | SOW-047 OBJ-010 | REQ-002 | AC-005 | VER-005 | The reviewer's reading of the diff against IF-07 and IF-03 `MustHold`, with VER-001 and VER-003 rerun at the reviewed commit |
| OUT-001 | SOW-047 OBJ-010 | REQ-008 CLM-001 | AC-006 | VER-006 | The delivering diff, read against CLM-001 |
