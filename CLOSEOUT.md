# Chirality Engine closeout

**On 20 December 2026 the owner concluded Engine as an independent product.**
The repository preserves the implementation, releases, tests and design record.
Existing applications can continue to use their selected revisions. There is
no active Engine roadmap, maintenance programme or successor release planned.

## Why the project ended

When Engine began, T3 Code was new. Whether it would attract sustained support
and develop in the direction Chirality needed was an open question. Building
Engine gave us a working way to put agents in engineering applications and
learn which responsibilities those applications needed to retain.

T3 Code has since developed the agent environment we set out to build.
Chirality chose it as the upstream direction for agent work, including
workflows and a custom frontend for App. Continuing to develop a parallel
environment would duplicate that investment. The most useful outcome of
Engine was learning where the agent environment ends and the engineering
application begins.

## What to use as a reference

| Reference | What it establishes |
| --- | --- |
| [v0.5.0](https://github.com/sgttomas/chirality-engine/releases/tag/v0.5.0) at [c453129](https://github.com/sgttomas/chirality-engine/commit/c453129dd3ef078bbe10ebc1a93c69133d566558) | Last published development milestone. Applications could embed Codex, Claude Code and Antigravity, supply tools, compose a desktop interface and use bounded sessions. |
| [efd6394](https://github.com/sgttomas/chirality-engine/tree/efd6394fd635c42fb872b397fe4e1569c794a60e) | Final development implementation. [Main checks](https://github.com/sgttomas/chirality-engine/actions/runs/50551314363) and the [full nightly](https://github.com/sgttomas/chirality-engine/actions/runs/50551323870) passed on this exact commit. |
| [Product requirements](docs/PRD.md), [decomposition](execution/_Decomposition/DECOMPOSITION.md) and [interface register](execution/PRODUCT_STRUCTURE.md) | Historical intent, allocation and technical contracts. Proposed work and open questions keep their original standing. Closure neither completes nor waives outstanding criteria. |

After v0.5.0, [eight comparisons](https://github.com/sgttomas/chirality-engine/pull/122)
examined shared work, host authority and recovery. The development tree includes
[tool attribution repairs](https://github.com/sgttomas/chirality-engine/pull/125)
and [conditional turn admission](https://github.com/sgttomas/chirality-engine/pull/126).
A host can ask to start a fresh turn only when idle. A definite refusal leaves
the message with the host without sending, steering or queuing it. Lost
confirmation can leave the result unknown. These changes are unreleased.
There will be no closeout release as v0.6.0 or v1.0.0.

### Qualification limits

The reference versions were Codex 0.174.0, Claude Code 2.1.337 and Antigravity
1.5.22. Recorded sessions, local stub exercises and hosted checks establish
different things. Live tests can skip when a binary is absent, and contained
live tests require explicit selection. The final development revision did
not undergo full three-supplier release qualification or downstream desktop
qualification. The authenticated desktop walkthrough and the revised
[Antigravity registration and revocation check](https://github.com/sgttomas/chirality-engine/pull/97)
remained outstanding at v0.5.0. Closing Engine supplies no new evidence for
either. Verify the actual runtime and platform before relying on them.
Supplier channels can advance independently of a pinned Engine revision.

Two historical failure reports have repairs on main. [#79](https://github.com/sgttomas/chirality-engine/issues/79)
is accounted for by [#82](https://github.com/sgttomas/chirality-engine/pull/82)
and [#85](https://github.com/sgttomas/chirality-engine/issues/85) by
[#86](https://github.com/sgttomas/chirality-engine/pull/86).
The final verification changes and the repair of a stale routing fixture
are recorded in [#127](https://github.com/sgttomas/chirality-engine/pull/127).

## Handover

T3 Code is the chosen direction for general conversation, agent coordination
and executable workflows. App can build on it to develop engineering
instruments. Each application decides which tools to expose, how its
interface can change and which actions it will accept. Work on composing
independent contributions belongs with Scale. Reusable methods can be
offered to Library. These are directions for the respective owners to
consider. No project inherits the maintenance of Engine by default.

The owner retains custody of this repository and decides any future use
of the Engine project identity. The Agent 0 development assignment ends
with closeout. Scheduled verification ends after final integration.
The existing licence and [third-party notices](THIRD_PARTY_NOTICES.md)
remain with the source.

Each consuming application owns its transition, including continued access
to existing work, compatibility, security updates and qualification of any
code it keeps. The transition has no common cutover date. This repository
does not migrate data, change a consumer's dependencies or establish that
T3 Code meets a particular application's requirements.

- Keep the repository address, commit history and release tags available.
  For existing builds, preserve the exact revision in each application's
  lockfiles. Use matching Rust and UI revisions. Preserve working profiles
  and confirm that people can find and continue existing conversations
  before retiring an old access path.
- A host replacing Engine should check which project, thread and turn can
  invoke an operation, what Stop actually revokes and how the host
  accounts for an operation already admitted. A restricted assistant
  also needs evidence about shell, file and network access outside its
  application tools. A custom frontend alone cannot enforce those limits.
- The [verified launcher](crates/anchor/src/lib.rs), [contained sessions](docs/embedding.md),
  [assignment contract](docs/assignment.md), [harness notes](docs/harnesses.md)
  and [conformance tests](crates/engine/src/testkit/conformance) remain
  available for selective reuse. A project taking code or a contract
  forward assumes responsibility for its maintenance and evidence.

## What we learned

**A shared interface earns its place by preserving a behaviour.** A busy
conversation may accept steering on one supplier and queue a message on
another. Both can be wrong for a question about a selection that may
change. Trying that case across all three harnesses gave us a precise
operation a host could use. It also showed why a display of idle state
cannot reserve a turn.

**The owner of the work must account for its effects.** An agent can stop
while an application is writing. Revoking further tool calls does not
determine whether that write took effect. The application needs its own
way to establish the outcome before retrying. This responsibility follows
the work into any replacement environment.

**An instrument can outlive its conversation.** Separating the Rust core,
transport, state and interface parts let a host choose its own presentation.
The application also decides how a person keeps, revises and operates an
instrument. The relationships between independently useful contributions
are a systems engineering concern. Neither requires a permanent Engine
service.

**Verification costs belong in engineering decisions.** On the final
feature change, post-merge mutation alone took almost three hours.
Independent examination exposed ordering failures even with every measured
changed line exercised. We kept direct regression tests, required review
on every PR and made coverage advisory and mutation selective. The
[verification decision](https://github.com/sgttomas/chirality-engine/pull/127)
records the trade-off and its limits.
