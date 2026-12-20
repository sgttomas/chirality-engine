# Chirality Engine product requirements

> **Historical requirements.** The owner ended independent Engine
> development on 20 December 2026. The direction toward v1.0 below is
> superseded. See the [closeout](../CLOSEOUT.md) for the final baselines,
> limitations and handover.

[v0.5.0](https://github.com/sgttomas/chirality-engine/releases/tag/v0.5.0)
is the starting point. The [product intentions](#product-intentions)
describe the direction toward v1.0. The [experiments](#experiments-for-the-next-direction)
explore ways to supply those capabilities.

## 1. Purpose and scope

Chirality Engine makes **agent harnesses available to applications**,
makes **application capabilities available to agents** and supplies
**reusable ways for people and agents to interact over shared work**.

A host application embeds Engine as a Rust library. A harness is a
supplier's runtime for an agent. Today a host can offer Codex, Claude Code
and Antigravity through one API, compose a conversation interface and
expose tools to the agents. Each application decides what it offers and
what changes it will accept.

As a harness gains capabilities, Engine should let hosts extend the
interactions they already offer. A third-party application where the person
works can itself become a place to interact with the agent.

### An example of the intended experience

A person working in a spreadsheet selects three rows and asks, “Which of
these changed since yesterday?” They can ask through Chirality App or,
where the spreadsheet supports it, from the sheet itself. They turn to
another view while the agent works. The question should still reach the
intended conversation. The agent should be able to examine the indicated
rows, explain which versions it compared and point the person back to a
difference in the sheet.

The person then asks to change a value. The workbook has unsaved edits.
Can the connection see them? Can it show the proposed change, apply it
only if the relevant inputs still match, and report the result? If it
can only read a saved copy, App needs to know that before offering the
operation. If the connection breaks during the write, App needs a way to
distinguish a confirmed failure from an unknown outcome.

A specialist host with its own table or model view should be able to
offer the same exchange. The program that owns the work determines what
a row, a change or a valid comparison means.

### Goals

1. Give applications reusable ways for a person and an agent to direct
   each other's attention, act on a project and inspect the effects
   together where the work is happening.
2. Make Workflow a first-class instrument. A person can choose a method,
   inspect its source and give it to the agent with a message.
3. Let independent applications embed a framework-free engine through one
   typed API and compose only the interface parts they need.
4. Give each harness equal standing. Expose differences in capability
   and allow a different implementation wherever it preserves the
   guarantees the application needs.
5. Keep modules small and single-purpose, boundaries typed and claims
   grounded in what the real suppliers do.
6. Let applications expose their operations to agents and retain
   authority over what each invocation may read or change.

## 2. What an application gets from Engine

### Chirality App and Engine

Chirality App uses Engine to provide a general-purpose scratchpad.
App owns the workspace and chooses how a person interacts with the
instruments it offers. Workflow is the first of those instruments.

Engine supports three relationships.

- **App directs a harness through Engine.** App can use Engine's workflow
  picker or build its own. It selects a harness for a new thread and
  sends the chosen workflow with a message. Engine supplies the
  instructions to that harness and returns events, questions and
  approval requests. The person can respond or stop the turn through App.
- **An agent invokes a host operation through Engine.** The host registers
  tools, for example a way to read an estimate. When the harness calls
  a tool through Engine's bridge, Engine identifies the project, thread
  and active turn. The host's handler decides whether to perform the
  operation and returns the outcome. Engine carries it back to the harness.
- **A person and an agent interact over shared work.** Engine supplies
  reusable parts for conversation, questions, approvals and examining
  changes. The proposal is to extend that exchange into connected
  applications. A person could ask about a selection in a spreadsheet
  and the agent could highlight the affected cells in that same sheet.
  App and a specialist host could offer this through the same Engine
  capability, each choosing how to present it.

### Standalone domain applications

A domain application can host the agent and supply operations on its own
model. It can compose selected parts in its own layout or use the Rust
API without any desktop interface.

| Interface | Engine supplies today | The host supplies |
| --- | --- | --- |
| Rust API | `chirality-engine` runs harnesses and exposes projects, threads, turns, workflows, requests, state and events. | Configuration, project choices and application tools. |
| Desktop integration | `chirality-engine-tauri` carries typed commands and events. `EngineClient` lets UI code use them through a transport. | The application shell, permissions and desktop services such as file dialogs. |
| Interface parts | `@chirality/engine-ui` supplies `StandardLayout`, individual parts and independently scoped conversations. The `@chirality/engine-ui/state` entry exposes state and hooks without CSS. | Which parts to use, what to show alongside them and how to present its own results. |
| Application tools | A harness can discover and call a host's tool catalog through Engine's bridge. A standard session can also use compatible external servers. | Tool semantics, authorization, effects and recovery. |

### Contained hosts

A contained host owns process launch, OS sandboxing, model relay,
admission and domain authority. It can use `chirality-engine-anchor` for
verified launch and `chirality-engine-adapters` for a bounded session
over its own transport. The [contained host contract](embedding.md)
defines the single-catalog boundary and records the remaining choices
about isolation, launch evidence and inspection of supplier traffic.

### Interaction and control in other applications

Consider a spreadsheet program that already knows its open workbooks and
can recalculate them. The proposal is for Engine to supply reusable
connections and interaction parts that App and a specialist host can both
use. Each host selects and authorizes the connections it needs. The
spreadsheet program remains responsible for the workbook.

**Interaction** lets a person and an agent direct each other's attention,
ask about the work and examine an answer in context. The host identifies
the conversation. The connected program identifies the work. Engine
should keep those two references together through the exchange. The host
chooses how the person directs a question and where the answer appears.

**Control** lets an authorized participant invoke an operation and learn
its effect. Highlighting a range, writing a value and committing a file
are different operations. A connection may support any subset. A person's
gesture, an agent's interpretation and authority to act remain distinct.

The host and the connected program set the limits on access. An
Engine-supplied connector would apply those limits. The same operation
can be reached in different ways.

| Who initiates the operation | Who admits it and what Stop can do |
| --- | --- |
| An agent through Engine's bridge | Engine requires an active turn lease (REQ-008). Stop withdraws it for further calls. The host retains custody of work it already admitted (REQ-018). |
| A harness calling a direct external server | The application and server enforce access and revocation. Engine does not proxy the call. Stopping the turn cannot by itself revoke the server's grant (REQ-009). |
| A person using a host control | The host identifies the caller and checks current authority with the owning program. The control has no turn lease. Cancellation depends on the program's ability to identify and stop the operation. |

Consider a proposed edit accepted after the agent's turn ends. The host
could apply it as a newly authorized action by the person, or ask the
agent to act in a new turn. Accepting the proposal cannot revive an
expired lease. How to choose the route and track the outcome remains
open (OQ-011).

## 3. Architecture and principles

### Four layers in v0.5.0

1. **Managed harnesses and verified launch.** Optional, unmodified Codex,
   Claude Code and Antigravity runtimes share a managed installation folder.
   The [verified launcher](../crates/anchor/src/lib.rs) runs the file it checked.
2. **Tool plane.** The supplier-facing tool contract is stateless Streamable
   HTTP MCP with JSON responses to POST. The loopback bridge serves in-process
   tools. Standard sessions can also connect directly to external servers.
   The two paths have different authority boundaries (§4).
3. **Harness adapters.** Each supplier has an adapter beneath the core's
   ports. Standard and contained sessions share adapter code. Contained
   hosts supply their own transport and a single catalog.
4. **Core and optional desktop kit.** A framework-free Rust library exposes
   projects, threads, turns, events, workflows and the person's actions.
   Hosts can compose the Tauri adapter, UI parts and state hooks, or use
   the standard layout.

### Principles for extending Engine

- **Keep capabilities explicit.** Distinguish what the harness offers,
  what a connection can do and what the host permits here. An available
  operation can still be refused for a particular object or state.
- **Keep the target intact.** A file, an unsaved draft, a view and a
  result computed from an earlier revision may all have the same name.
  Preserve the distinctions the owning application makes. Expose any
  limit on resolving them again.
- **Make the means replaceable.** An existing program, an Engine connector,
  a host tool or a harness-native facility can supply an operation. Judge
  equivalence for the particular use, including what was examined, what
  could change and what can be recovered after failure.
- **Let an interaction grow in parts.** A harness might gain the ability
  to read a live selection while a connector still supplies highlighting.
  Engine should let a host use both together. Adding a way to read must
  never silently extend permission to write.
- **Respect the limits of control.** State which operations Engine actually
  mediates. A supplier with an independent route to a file can act outside
  a connector. A host that requires exclusive control must constrain every
  other write path.

### How a connection might work

A spreadsheet plug-in could send a question to one running host over
a local channel controlled by that host. The person might choose a host,
project and thread each time or associate a view with a conversation.
Until the destination is clear, the question and selection stay in the
spreadsheet. The host must verify the caller, source and permission to
send to that conversation before admitting a message. A thread identifier
alone grants no access. How to establish and withdraw this connection
remains open (OQ-010). Engine stays embedded in the host.

In the other direction, a host can already register operations through
`EngineConfig::tools`. Its `AppTools` handler could use a connector that
keeps track of the open document and selection. The harness would still
use the existing stateless tool contract. Today `EngineConfig::external`
accepts stateless Streamable HTTP MCP servers. It cannot register a stdio
executable directly.

An adapter declares the actions it supports at its Tested Version.
Availability of a particular document or connection can change during a
turn. A tool may still be listed after a disconnect. Its handler must
refuse an unavailable operation. How to reflect that loss in a running
session is open (OQ-007). Which connectors Engine should maintain is
also open (OQ-012).

## 4. Requirements

The principles in §3 guide design choices. The intentions below describe
proposed outcomes. The [inherited requirements](#established-capabilities-and-inherited-requirements)
describe the capabilities to preserve. The hypotheses in §5 and open
decisions in §9 leave room to change how an outcome is achieved.

### Product intentions

INT-01 through INT-05 and EXP-01 through EXP-03 concern standard
sessions. They leave `IF-14` unchanged. A contained host can offer its
own controls outside the session. Inside it, the single catalog, memory
bound and termination rules still apply. A new supplier feature gives
that session no new authority.

- **INT-01 · Access to harnesses.** Let a host use the same operations to
  direct different harnesses and discover what each offers. Where a
  supplier adds a useful interaction, expose it through the typed adapter
  after checking what the supplier actually offers. Other harnesses can
  keep their existing capabilities. See EXP-01 and EXP-02.
- **INT-02 · Shared attention.** Let either participant point to work and
  the other inspect it in context. Keep the exchange with the intended
  host, project and thread. Require an authorized source and destination
  for an incoming question. Preserve what was indicated at the time,
  where available. Following later selections requires a separate choice.
  If either reference expires, invite a fresh choice. Never silently
  substitute the active thread, current focus or a saved copy. See EXP-02.
- **INT-03 · Application control.** Let a host expose operations and
  reuse connections across applications. Carry the intended target and
  the owner's preconditions with the request. Report what was proposed,
  attempted, applied, refused or left uncertain. Provide a way to stop
  the intended operation where supported and inspect its effects before
  retrying. See EXP-02.
- **INT-04 · Composable interactions.** Let a host use the same operations
  from conversation, a familiar instrument or a custom control, including
  one written by an agent. The host decides where software can run and
  what it can reach. Generating a control grants no additional authority.
  See EXP-03.
- **INT-05 · Continuity across contexts.** Let a host refer back to the
  work and inputs a result actually used, where available. The owning
  application keeps any durable evidence. Engine should distinguish that
  basis from today's state and report what cannot be established. When
  a different harness takes up the work, resolve live references,
  capabilities and access again. An artifact reference conveys no account,
  permission or live session. See EXP-01.

### Established capabilities and inherited requirements

v0.5.0 shipped with the required pull request checks. Extended release
qualification, including the owner's live desktop sign-in walkthrough
and the [revised live Antigravity registration check](https://github.com/sgttomas/chirality-engine/pull/97),
remained incomplete at publication. The [product structure](../execution/PRODUCT_STRUCTURE.md)
identifies the technical contracts and where each is defined.

#### Hosting and lifecycle

- **REQ-001.** The engine is independent of applications and UI frameworks.
  It offers one typed Rust API with generated TypeScript types. Engine and
  interface exchange typed data throughout.
- **REQ-002.** The person chooses a harness for a new thread, then the
  model and settings it offers. A thread keeps its harness and saved
  settings across changes of default and restart. Claude Code's Full
  access selection is never saved or restored. A missing executable,
  sign-in need or startup failure affects only that harness.
- **REQ-003.** The person can install, cancel, update and roll back official
  runtimes from the desktop. Downloads require their request. Engine bundles
  no harness and searches no `PATH`. Each release is checked by checksum and
  version probe. The snapshot reports Minimum and Tested Versions. A
  below-minimum release cannot be installed, promoted, restored or started.
  An active one shows as incompatible. Failure or cancellation preserves
  the working installation. Running sessions continue on their version.
  New native sessions use the promoted version. Codex moves its shared
  process only when idle, with Apply available for a pending restart.
- **REQ-004.** Every Engine launch of a harness uses `Anchor`. It checks the
  digest before execution, runs the same file it checked and returns a
  typed error if the platform cannot establish that identity.
- **REQ-005.** Each supplier owns its profile and authentication. Engine
  never enters, reads or stores a supplier credential. The desktop offers
  sign-in, cancellation and renewal through the supplier. A supplier can
  reuse a valid profile across restarts.
- **REQ-006.** A Rust host may supply an executable through `path_override`.
  That installation is unmanaged. The standard interface has no such mode.

#### Tools and authority

- **REQ-007.** All three harnesses receive application tools through the
  same stateless Streamable HTTP MCP contract in standard and contained
  mode. The tool plane uses POST with JSON responses, without SSE or
  stdio child servers.
- **REQ-008.** The loopback bridge privately registers a bearer for one
  supplier process or session. It compares it in constant time and keeps
  it out of formatting, serialization, logs and Engine persistence.
  Discovery can precede a prompt. A tool call requires the caller's own
  active turn lease. Stop, completion and shutdown withdraw authority.
  Payloads, concurrency, time and encoding memory are bounded. A caller
  cannot reuse an admitted request ID on the same server. The host may
  inspect raw arguments.
- **REQ-009.** By default, standard sessions can carry zero or more
  application tool namespaces, direct external servers and Engine's
  reserved `chirality` namespace. Applications cannot claim reserved names.
  - **Direct servers.** The application and server enforce admission,
    attribution and revocation. Servers configured without authentication
    receive no authentication header. If a server requires one and the
    harness lacks `external_mcp_auth`, Engine refuses the session before
    requesting a header or launching the supplier. This applies to
    Antigravity 1.5.22. See [per-session headers and their lifetime](harnesses.md#the-applications-own-mcp-servers).
  - **Restricted standard launch.** Only Claude Code supports
    `ToolPolicy::ApplicationCatalog`. It requires a host catalog and
    excludes Engine orchestration. Engine rejects a configuration combining
    this policy with any external server. Selecting a named Antigravity
    agent is a separate setting.
  - **Contained sessions.** One host catalog is available. External servers
    and Engine orchestration are excluded.

#### Conversation and work

- **REQ-010.** The core owns projects, threads, turns, numbered events,
  workflows and the person's actions. It reaches every harness through
  the same ports and depends on no adapter. Public operations identify
  the harness by `Harness` and its declared capabilities.
- **REQ-011.** The interface offers actions by declared capabilities.
  Engine refuses undeclared actions, including unsupported attachments
  and mentions, before they reach the supplier. It fabricates no event.
  Without mid-turn steering, messages sent during a turn wait in memory
  for delivery in order as separate turns. The waiting list comes from Engine.
- **REQ-012.** In standard sessions the supplier's approvals and questions
  reach the person unaltered. The API carries their answer back unchanged.
  Engine never answers on the person's behalf or adds a permission model
  over the supplier's. A contained session ends on a request to the client.
- **REQ-013.** Engine discovers workflows afresh in configured roots and
  the project. The person can inspect name, summary, source and instructions
  and select a workflow for a message. The instructions read for that
  message enter the conversation. Engine's history view identifies the
  workflow by path. It does not recover the earlier instructions from a
  file that has since changed.
- **REQ-014.** Each event is numbered. Snapshots and thread reads carry
  sequence positions so gaps can be detected and repaired by reading
  again. Apply every event after the read's position, including where a
  Codex history response overlaps later events. Native adapters load
  history on open and keep the live conversation in memory. Durable
  history stays with the supplier.
- **REQ-015.** An agent can assign work, message another thread, list and
  read threads and close an assignment. The receiving thread cannot start
  above the assigner's access. An increase requires a supplier permission
  request to the person. [Eight of nine pairs](assignment.md) can assign.
  Antigravity as recipient requires Full access on Codex or an explicitly
  selected and confirmed Full access turn on Claude Code. Antigravity
  cannot establish that ceiling for another Antigravity thread.
- **REQ-016.** Subagents can be seen, followed, read and stopped where the
  supplier exposes those actions. Codex and Claude Code support them.
  Antigravity exposes the tool call and activity on the parent session
  without a separate subagent read or Stop.

#### Containment, composition and evidence

- **REQ-017.** A contained host can use each harness with verified launch
  and its own transport. Engine enforces a catalog-only policy on activity
  it observes. A violation or unrecognized tool activity ends the session.
  Fixed structures reserve their capacity at startup. Dynamic buffers
  count against a bound computable before session startup. Engine supplies typed
  refusals, item classes and one terminal cause with fixed precedence,
  readable after close. The [contained host contract](embedding.md)
  describes what each runtime can still offer and what the host must enforce.
  The host supplies the launch. The session cannot independently certify
  how the host launched the process.
- **REQ-018.** The application owns its catalog, authorization and outcomes.
  Every admitted application call through the bridge reaches its handler
  with project, thread and turn. The application retains custody of work
  already admitted if the caller goes away. Stop does not undo an edit.
- **REQ-019.** The Tauri adapter carries one `engine:<method>` command per
  IPC-callable operation. Subscription uses the marked event channel.
  Applications can compose UI parts and independent conversation views in
  their own layouts. `StandardLayout` uses the same parts. All use only
  public Engine operations and state.
- **REQ-020.** Exercise each supplier at its Tested Version with a scratch
  profile and a local stub model. Interface tests replay Engine-produced
  data. Distinguish replay, real runtime exercises and steps requiring the
  owner's sign-in. A control replay cannot establish browser handoff or
  successful authenticated use.
- **REQ-021.** Each supplier starts in its own process group. On exit or
  process shutdown the supervisor ends the group before reaping the
  supplier, where the OS permits. On Unix, processes that leave the group
  escape that guarantee. Stopping one Codex turn leaves the shared
  app-server running.

## 5. What would show that Engine works?

### Continuing scenarios

1. **First use and harness lifecycle.** With each harness alone, install
   from the desktop, observe progress, cancel and retry. Use the supplier's
   own sign-in, add a project and obtain a reply. Renew an expired login
   from an open project. Update and roll back without disturbing a running
   turn. Apply a pending Codex restart when idle. Quit and find the threads
   under their original projects. A person using another harness never
   needs Codex.
2. **Standalone domain application.** From a separate repository, compose
   the client, state hooks and selected parts without `StandardLayout`.
   Exercise the application's tools on each harness. Confirm each call
   reaches the right project and active turn, and a new call after Stop
   is refused.
3. **Contained session.** Launch each harness by digest under the host's
   restrictions. Exercise the catalog, an out-of-catalog action and a
   refusal. Check termination, the cause after close, revocation and the
   memory bound against [IF-14](embedding.md). Distinguish the supplier's
   actual offers from what the bridge will admit.
4. **Cross-harness workflow and assignment.** Pick a workflow, answer a
   supplier request, examine a diff and fork where supported. Assign work
   across harnesses, exchange messages, read the reply and receive a
   report. Open, address and stop either thread. Check refusal where the
   access ceiling cannot be established.
5. **Test fidelity.** Compare real runtime exercises with recordings at
   the [reference versions](harnesses.md#reference-versions).
   Check the interface against data the engine produced. Include failures,
   interruptions and a return to work after restart.

### Experiments for the next direction

Each trial asks what Engine needs to make available to its callers.
Use the simplest available means first. The same behavior may be worth
supporting through several different interfaces.

#### EXP-01 · What can a host already do with files and workflows?

**Hypothesis.** For work on a saved version, the existing project,
workflow and conversation interfaces may suffice.

Give the agent two saved workbook revisions and a workflow for comparing
them. Ask for a separate comparison. Inspect the originals and reopen
the result in the owning program. Which inputs and instructions were
actually used? Can a different supported harness use the same artifacts
without access to the first conversation?

Replace the workflow at the same path. A fresh selection should read the
new text. Reopening last week's result should never imply that the new
text produced it. Identify what the host can already establish, what is
unknown and what would require a more precise reference.

#### EXP-02 · What changes when the work is live?

**Hypothesis.** Engine can supply reusable interactions for identifying
a target, inspecting it, proposing an operation and returning its outcome.
The connection to each program supplies the meaning and limits of those
operations.

Connect App and a specialist host to the same workbook. With two views
and several threads open, ask from the sheet before choosing a destination.
Does either host receive the question or selection prematurely? Choose
one thread, send the question and switch focus to the other host. Check
that only the intended conversation receives it and that the agent can
point back to the indicated rows, including unsaved changes. Repeat with
the view, thread or host closed. Try an unapproved workbook macro or
another local process as the caller. Verify that neither can submit a
message or start a turn.

Change which rows match a filter. Reading the original three rows and
applying the filter again now give different answers. A connection may
support one, both or neither. Try a workbook outside the grant and verify
that the connection refuses it.

Where a harness can read the selection directly, try replacing just that
part of the connection. Can the agent still point back through the
spreadsheet's own controls? Check that the two routes agree on the rows,
the unsaved values and the scope of access. Disconnect the connector.
Can the host keep the supported read available while withdrawing the
option to highlight cells? Try a call through a stale catalog too. Check
which access paths the host can actually revoke.

Let the turn that proposed an edit end. Change a contributing cell or
withdraw access before the person accepts the proposal. Verify that the
expired lease admits no calls and the host checks the current conditions.
A fresh read alone cannot protect a subsequent write from another edit.
Where that protection matters, offer a proposal or separate copy unless
the program can enforce the conditions at the time of the write.
Declining a proposal must preserve manual changes. After an interruption,
inspect the actual document before retrying an uncertain operation.

Two cases test whether the same interaction works outside a spreadsheet.

- **Saved and unsaved alternatives.** A base estimate, a saved alternative
  and an unsaved preview finish on the same date with different staffing.
  Ask to create a new alternative from the preview. Check the inputs
  copied, the source draft left intact and the separate decision to run
  the calculation. The finish date alone would hide the wrong target.
- **Several documents.** An edit depends on a model and a rule pack.
  Change the rules alone. Can the host refuse the entire edit even though
  the model revision still matches? Stop the agent's turn after the
  model changes. Check that late bridge calls are refused. Separately,
  try cancelling an operation the host already admitted. Can the host
  identify that operation and establish what took effect?

#### EXP-03 · Can a host change the interface without changing authority?

**Hypothesis.** A host can reuse the same underlying operation through
a bridge tool, a host control and a supplier-native interaction. Each
route must enforce the authority appropriate to its caller.

Have the agent assemble a control that moves an interval in a working
copy and shows the effect on several jobs. Try an existing operation
first. Then try a calculation the program does not supply. Establish
where a new arrangement of parts suffices and where new code or a new
domain operation is needed.

Exercise the same case through each available interface. Can the host
identify the same affected objects and results, preserve qualifications
and refuse the same forbidden edit? Narrow the grant and try again.
A generated control that bypasses the program's rules fails the trial
even if every displayed answer looks correct. A host that chooses to
keep the control must be able to distinguish keeping it from authorizing
a future run.

### What counts as useful evidence?

Compare each operation with the target and effect the owning program
reports. A comparison that finds no differences after reading zero rows
cannot stand in for one that examined all three. For the person, could
they direct the agent to the right work, inspect the answer where it
matters and recover from a mistake? For the host, could it replace a
harness or connection without reimplementing that interaction or silently
losing a guarantee? If the existing route works as well, keep it.

## 6. Platform and compatibility

- **Platform.** macOS on Apple silicon is primary. Keep platform seams
  clean so Windows and Linux can follow without redesign.
- **Delivery.** Each application has its own repository and pins one
  Engine revision for its crates and interface package, with no registry.
  A contained host can take just the parts it uses.
- **Breaking changes.** Applications update when adopting a revision.
  Engine carries no compatibility shims or deprecated forms between
  revisions. The shared managed-harness folder layout (`IF-04`) stays
  compatible across revisions unless explicitly versioned.

## 7. Non-goals

- A second store of supplier conversations, a general records ledger,
  workflow stages, staleness tracking or a declared workflow position.
  An owning program can check a revision when a particular act requires it.
- A permission or trust model layered over the supplier's own. Domain
  authorization and operating-system containment remain with the host.
- A universal document model, editing vocabulary, renderer or window
  manager. The application owns its experience, domain rules and release.
- Hosting one application inside another, an Engine runtime for executing
  generated controls, or a standalone Engine daemon, CLI or network
  service. A custom control in EXP-03 runs under its host's authority.
- Unrequested explanations, warnings and disclosures, state words and
  counters the person has to interpret, or requirements, tests and reviews
  about interface wording.
- Hand-shaped data between Engine and interface, product files over about
  600 lines or modules with several jobs. The mechanical size check was
  deferred beyond v0.5.0.

## 8. Design references

- [Using the parts](../README.md#using-the-parts-in-an-application)
  shows what the desktop host supplies. [Harnesses](harnesses.md),
  [assignment](assignment.md) and [contained sessions](embedding.md)
  describe supplier behavior, guarantees and limits.
- [T3 Code](https://github.com/pingdotgg/t3code) and the
  [patterns examined here](t3code-patterns.md) inform harness integration
  and conversation design. Chirality 3.0.1 at `cf4653526d2aa24976069275878f4fd4bedd0b9c`
  is a reference for visual language. Chirality App v4 at
  `app-v4/reference-main` and `app-v4/reference-interface` informs §7.

## 9. Decisions and open questions

### What v0.5.0 settled

| Ref | Decision or finding carried forward |
| --- | --- |
| OQ-001 | Codex uses MCP for application tools in standard and contained sessions. An action the supplier never exposes cannot be observed by Engine. |
| OQ-002 | Subagent visibility and Stop depend on what the supplier exposes (REQ-016). |
| OQ-003 | The routing index retains thread identity and assignment relationships. The supplier retains conversation history (REQ-014, REQ-015). |
| OQ-004 | The application and its direct external servers enforce access. Antigravity 1.5.22 is refused an authenticated external server because standard sessions can retain headers. A live Codex connection retains its header until unload or restart. |
| OQ-005 | Adapters declare capabilities. Engine supplies queued delivery where mid-turn steering is absent (REQ-011). |

### What remains open

| Ref | Decision and evidence needed | Who decides and when |
| --- | --- | --- |
| OQ-006 | What can a host reliably refer to after a conversation ends? Try saved revisions, a changed workflow and an unavailable source in EXP-01. | Engine and App owners before promising that an exchange can be resumed elsewhere. |
| OQ-007 | What can a live connection identify, follow and safely change? In EXP-02, vary inputs and access. If a capability disappears, compare refusing that operation with reopening the session. | Engine and the host owner before offering live control or promising a protected edit. |
| OQ-008 | Which parts can the host safely offer for composition? Examine the operations, actual access paths and effects of a new control in EXP-03. | The host decides what may execute before live use. Engine's owner decides what reusable support to supply. |
| OQ-009 | When can a supplier capability replace an Engine component? Try the same operation under both, including an unavailable target and a refusal. Identify any guarantees that differ. | Engine's owner with the consuming application before declaring equivalence or retiring a connector. |
| OQ-010 | How can a person choose the destination across hosts, and how can the host verify the caller and source? In EXP-02 compare a fresh choice with a prior association after access is revoked or a host closes. | Engine and the participating application owners before allowing questions from another program. |
| OQ-011 | Who executes an accepted proposal after the turn ends, and how can the person cancel it or establish its outcome? Compare a host operation with a request to a new turn in EXP-02. | Engine and the host owner before offering delayed execution or promising cancellation. |
| OQ-012 | Which connections should Engine supply directly? Try reusing one connector from two hosts and identify what each must still implement and maintain. | Engine's owner with the consuming applications before committing to support a specific program. |
