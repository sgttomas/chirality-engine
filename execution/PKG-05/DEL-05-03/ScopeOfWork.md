---
schema: chirality-deliverable-sow/v1
deliverable_id: DEL-05-03
package_id: PKG-05
decomposition_basis: execution/_Decomposition/DECOMPOSITION.md
project_scope_refs: [SOW-030, SOW-066, SOW-089, SOW-090, SOW-091, SOW-092, SOW-146]
package_objective_refs: [OBJ-006]
---

# Scope of Work — DEL-05-03 External MCP Servers

## Purpose and Objective Traceability

An application may serve some of its tools from its own stateless HTTP MCP
server rather than in-process. This deliverable wires such a server directly
to the harness a standard session runs, with no engine proxy in between, and
gives an authenticated server a fresh header for each session from the
application's own callback. A header must not outlive the authority it was
issued for, so a harness that keeps the header on disk is refused an
authenticated server before the callback is ever asked, while an
unauthenticated server still works there.

It serves SOW-030 and SOW-066 under OBJ-006
(`execution/_Decomposition/DECOMPOSITION.md` §8, §13 and §14). The remaining
check of header freshness on an already-loaded Codex thread lands here
(`G2-11`).

- **OUT-001** — IF-03 additions: an external-server configuration (namespace, URL, authenticated or not), the application's auth callback, and the `external_mcp_auth` capability flag, with the bindings regenerated.
- **OUT-002** — Wiring of external servers in the Codex, Claude Code and Antigravity adapters for standard sessions.
- **OUT-003** — Stub external server scenarios on each harness, including header freshness on an already-loaded Codex thread.
- **OUT-004** — A statement in IF-03's documentation and `docs/harnesses.md` of who enforces turn admission, attribution and revocation for a direct external server.

## Deliverable Definition — Ontology

**Terms.**

- *External MCP Server.* An application's own stateless Streamable HTTP MCP server, reached by the supplier directly at the URL the application gives.
- *Authenticated server.* An external server that requires a header; its value comes only from the application's auth callback.
- *Auth callback.* An application function the engine invokes once per session an authenticated server is wired to, given that session's project and, where the harness knows it before the server is wired (every Claude Code session and a Codex `thread/resume`), its thread, returning the header for that session. On a Codex `thread/start` or `thread/fork` the thread is none, and a fork names the thread forked (`forked_from`): Codex `0.174.0` gives the new thread's ID only in its answer to the request that carries `config.mcp_servers`, and names the calling thread in each call's `_meta.threadId`.
- *Session.* For Claude Code and Antigravity, one supplier session. For Codex, one `thread/start`, `thread/resume` or `thread/fork` request that carries `config.mcp_servers`.
- *`external_mcp_auth`.* The capability flag by which an adapter declares whether its harness, at its Tested Version, can be given an external server's header without keeping it beyond the session. Codex `0.174.0` and Claude Code `2.1.337` declare `true`; Antigravity `1.5.22`, which keeps a server's registration, header included, in a `0o600` live-session database, declares `false`.
- *Already-loaded Codex thread.* A Codex thread whose app-server holds it open; a `thread/resume` of it keeps the live MCP connection until the thread is unloaded and reopened.

**Boundary.**

- **CLM-001** — The engine's own bridge and its bearer are `DEL-05-01`'s, and Codex's wiring to that bridge is `DEL-05-02`'s. Showing that no external server reaches a contained session is `DEL-06-01`'s for Codex and `DEL-06-02`'s for Claude Code and Antigravity.
- **CLM-002** — For a direct external server the application enforces turn admission, attribution and revocation with the per-session header its callback issued; the engine's `TurnLease` does not cover such a server. The engine serves no proxy in front of it.

## Completion and Reliance Basis — Epistemology

### Requirements

- **REQ-001** — IF-03 carries an external-server configuration naming a namespace, a URL and whether the server is authenticated; the namespace counts among the session's `0..N` and cannot be a reserved one. IF-03 carries the auth callback, and IF-13 the `external_mcp_auth` flag each adapter declares.
- **REQ-002** — The external-server configuration belongs only to the standard session path; nothing in the contained session's inputs can carry one.
- **REQ-003** — On a harness that declares `external_mcp_auth: true`, the callback is invoked once for each session an authenticated server is wired to, with that session's project and thread as the auth callback's term states, and the header it returns is passed only to that session's supplier. The engine never writes the header to a file, a log or engine persistence.
- **REQ-004** — On a harness that declares `external_mcp_auth: false`, opening a session with an authenticated external server returns a typed refusal before the callback is invoked, and an unauthenticated external server is wired and works.
- **REQ-005** — Each adapter's `external_mcp_auth` rests on what its supplier does with the header at its Tested Version, and is re-examined whenever that Tested Version moves. A harness found to keep the header beyond the session declares `false`.
- **REQ-006** — The supplier connects to the external server directly; the engine opens no listener and forwards no request for it. IF-03's documentation and `docs/harnesses.md` state CLM-002.
- **REQ-007** — On Codex, the stub server records which header the requests of an already-loaded thread carry after that thread is resumed with a fresh header from the callback.
- **REQ-008** — The delivering change regenerates the bindings and updates the wording of `docs/harnesses.md` and the standing in `docs/PRD.md` that it makes untrue.
- **REQ-009** — This deliverable shall perform no act owned by another deliverable: the engine's bridge and bearer (`DEL-05-01`), Codex wiring to that bridge (`DEL-05-02`), and showing no external server reaches a contained session on Codex (`DEL-06-01`) and on Claude Code and Antigravity (`DEL-06-02`) are each cited to its owner in CLM-001.

**Decided.**

- **TBD-001** — Closed by the owner's decision (Option A, 2026-12-09; `G2-11`): a live Codex `0.174.0` connection keeps its header until the thread unloads or Codex restarts, as REQ-007's observation shows, and the engine claims per-session freshness on Codex no further than IF-03's documentation states.

### Acceptance criteria

- **AC-001** — On Codex and on Claude Code, a stub external server receives, for each of two sessions, the header the callback issued for that session, the two differ, and the callback was invoked once per session with the session's project and, as the auth callback's term states, its thread (none on a Codex `thread/start` or `thread/fork`, a fork naming the thread forked).
- **AC-002** — On Antigravity, opening a session with an authenticated external server returns the typed refusal, the callback's invocation count stays zero and the stub server receives nothing; an unauthenticated external server on Antigravity is discovered and called.
- **AC-003** — The external-server configuration is reachable only from the standard session path.
- **AC-004** — After start, resume, fork and close on Codex and on Claude Code, no file in the scratch profile, the project folder or the temporary folder contains the external header; and the observation that sets each adapter's `external_mcp_auth` is recorded at its Tested Version.
- **AC-005** — The delivering pull request records which header the stub server received from an already-loaded Codex thread after a resume with a fresh header, and IF-03's documentation claims no more freshness on Codex than that record shows.
- **AC-006** — The change adds no engine listener or forwarder for external servers, and IF-03's documentation and `docs/harnesses.md` state CLM-002.
- **AC-007** — Bindings equal a fresh `npm run bindings`.
- **AC-008** — An independent reviewer finds the change meets IF-03's and IF-13's `MustHold`, and performs no act CLM-001 assigns elsewhere.

## Production and Verification Method — Praxeology

**Method choices.**

- The refusal on a `false` harness is decided from the adapter's declared flag before any callback or supplier launch, so the order is fixed by construction rather than by timing.
- Each harness is given the header in the same way it is given the bridge bearer (`config.mcp_servers` on Codex), so no second wiring path is added.
- The stub external server is a loopback test server that records every request's headers; it runs against the real runtimes locally and at release, and pull requests replay recorded frames.

**How each criterion is examined.**

- **VER-001** — AC-001, executable check (observes the headers the stub server receives per session, and the callback's invocations and inputs, on Codex and Claude Code): fails an implementation that caches one header across sessions, invokes the callback without the session's project, or without its thread where the harness knows it before the server is wired, or sends a header to the wrong session.
- **VER-002** — AC-002, executable check (observes the open's result, the callback's invocation count and the stub server's request log on Antigravity, for an authenticated and an unauthenticated server): fails an implementation that invokes the callback and then discards its header, which leaves a count of one, or that refuses unauthenticated servers too.
- **VER-003** — AC-003, judgment by the independent reviewer of the delivering pull request: reads every path that constructs session inputs and confirms that only standard session opens can take the external-server configuration.
- **VER-004** — AC-004, executable check (observes every file the run wrote under the scratch profile, project and temporary folders, searched for the header bytes; and, at each Tested Version, whether the supplier keeps the header): fails an implementation that writes the header to the Codex home or a Claude Code configuration file, or a flag that contradicts the supplier's recorded behaviour.
- **VER-005** — AC-005, executable check (observes the header on the stub server's requests from an already-loaded Codex thread after a resume with a fresh header) and judgment by the independent reviewer (whether IF-03's documented guarantee matches that observation): fails a change that states per-session freshness on Codex the observation does not support.
- **VER-006** — AC-006, judgment by the independent reviewer of the delivering pull request: reads the diff for any engine listener, forwarder or `TurnLease` wrapping of an external server, and reads the documented statement against CLM-002.
- **VER-007** — AC-007, comparison with a named reference: the committed bindings against a fresh `npm run bindings`; fails a change that hand-edits or leaves stale the generated types.
- **VER-008** — AC-008, judgment by the independent reviewer of the delivering pull request: reads the diff against IF-03 and IF-13 `MustHold` in `execution/_Decomposition/DECOMPOSITION.md` §12 and against CLM-001, and runs VER-002 and VER-004 at the reviewed commit themselves, since tool permission boundaries and credentials handling are high-consequence.

## Governing Values and Decisions — Axiology

- **AX-001** — *A header lives no longer than its authority.* Better is no external header kept anywhere beyond its session. This is never bought by handing a header to a supplier known to keep it, or by claiming freshness an observation has not shown.
- **AX-002** — *No proxy.* Better is less engine code between a supplier and an application's server; the target is none. This is never bought by leaving unstated who enforces admission, attribution and revocation for that server.

## Output and Evaluation Matrix

| Output | Objective refs | Requirement/claim refs | Acceptance refs | Verification refs | Evidence expectation |
|---|---|---|---|---|---|
| OUT-002 | SOW-030 OBJ-006 | REQ-001 REQ-003 | AC-001 | VER-001 | Distinct issued headers per session reach the stub server on Codex and Claude Code |
| OUT-002 | SOW-030 SOW-066 OBJ-006 | REQ-004 | AC-002 | VER-002 | Typed refusal with zero callback invocations; unauthenticated server works on Antigravity |
| OUT-001 | SOW-030 OBJ-006 | REQ-002 | AC-003 | VER-003 | Only standard session opens take the configuration |
| OUT-003 | SOW-066 OBJ-006 | REQ-003 REQ-005 | AC-004 | VER-004 | No header bytes in written files; each flag matches the recorded supplier behaviour |
| OUT-003 | SOW-030 OBJ-006 | REQ-007 TBD-001 | AC-005 | VER-005 | The recorded header after resume of a loaded Codex thread, and documentation that matches it |
| OUT-004 | SOW-030 OBJ-006 | REQ-006 CLM-002 | AC-006 | VER-006 | No engine proxy; CLM-002 stated where applications read it |
| OUT-001 | SOW-030 OBJ-006 | REQ-008 | AC-007 | VER-007 | Bindings zero-drift |
| OUT-001 | SOW-030 SOW-066 OBJ-006 | REQ-009 CLM-001 | AC-008 | VER-008 | The diff read against IF-03, IF-13 and CLM-001, with the decisive checks rerun |
