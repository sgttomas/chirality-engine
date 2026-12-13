# Chirality Engine product requirements

**Discussion draft toward v1.0.** The [product intentions](#product-intentions-for-discussion)
and [experiments](#experiments-for-the-next-direction) propose a direction
beyond [v0.5.0](https://github.com/sgttomas/chirality-engine/releases/tag/v0.5.0).
The choice of implementation and release remains open.

## 1. Purpose and scope

Chirality Engine is an embeddable Rust library. Today an application can
let a person choose the agent runtime (the *harness*), use a workflow
in conversation and work with the application's own tools. Our aim is to
give applications reusable ways for the person and agent to develop
**the work, the method and the instruments together**.

A person can begin with a question, point out a mistake, demonstrate a
better way or try something the agent makes. In doing so they may discover
what is worth doing and acquire a capability they would not have known
to ask for. Sometimes the answer alone is worth keeping.

### A decision that changes the method

A project lead wants to finish a job earlier. A workflow asks who is available.
The agent proposes moving production into an empty afternoon. The lead
points to three rows in a filtered workbook. The person with the empty
calendar is the only one qualified to review those jobs.

The agent makes a comparison that shows which reviews would go uncovered
if the lead moved the work. The lead corrects one interval. Together they
try a different allocation and add a question to the workflow. *Who could
take over the reviews?* The comparison may itself be worth using again.

Then the lead says, “Check these every Friday.” Do they mean those three
jobs, whatever matches the filter on Friday, or jobs like these examples?
Today the answers coincide. Next week a fourth job qualifies and one drops
out. The agent can show the lead that case now, while the choice is still
open. The lead can choose, revise the idea or leave it there.

Engine must make room for this exchange in many applications. Staffing,
the meaning of qualification and the value of an earlier finish belong
with the people and programs doing that work.

### Goals

1. Let a person work with an agent on a project, even when what they
   want becomes clear only through trying something.
2. Make Workflow a first-class instrument. A person can pick and use a
   method in conversation, discover a way to improve it and try the revision.
3. Let independent applications compose the capabilities they need through
   one typed API, with no application or UI framework dependency in the core.
4. Give each supported harness equal standing. Expose differences that
   matter to the undertaking and let a better implementation take over
   wherever it can preserve what the person relies on.
5. Keep the implementation exemplary, with small, single-purpose modules,
   typed boundaries and evidence from what the real suppliers do.

### Provisional vocabulary

These terms describe roles something can play in use. A workbook can be
an artifact someone hands over, an instrument they calculate with and a
representation of a plan, all at once.

| Term | Meaning here |
| --- | --- |
| Undertaking | What someone is trying to accomplish or understand. Its identity can change as the work develops. |
| Artifact | An expression or result of work that someone can examine, change, retain or exchange. |
| Instrument | A means of examining, expressing or doing work. |
| Workflow | An instrument expressing a method that someone can read, use with an agent and revise. |
| Representation | A way the work is expressed, such as a drawing of a model. The view can change while the model stays the same. |
| Shared attention | The person and agent can establish what each is referring to and direct one another back to it. |
| Reciprocal development | Using an instrument changes what the participants understand or can do. They can change the instrument in turn and try it again. |

### Four perspectives on the same decision

| Perspective | In the example | Question for Engine development |
| --- | --- | --- |
| Ontology | Production capacity and review capacity make different claims on the same hours. | Which distinctions must survive a change of representation? |
| Epistemology | An empty calendar omits a review commitment. | Can someone inspect the basis of an answer and show where it fails? |
| Praxeology | Move an interval, examine the consequences, then try a substitute reviewer. | Can a person change the way the work is done while doing it? |
| Axiology | An earlier finish may leave essential work unchecked. | Can the person compare what matters to them and decide what to keep? |

A correction can communicate a distinction the person has never put into
words. The four perspectives guide design and judgment. The practitioner
can leave that knowledge implicit.

## 2. Consumers and responsibilities

A host is the application embedding Engine. The program that controls the
work may be the host itself or a separate program it connects to.

| Participant | Responsibility |
| --- | --- |
| Practitioner and collaborators | Decide what they mean, what matters, what to share and which results or methods to rely on. |
| Engine | Supply reusable interactions, harness integration, typed operations and optional interface parts. The proposed scope includes reusable connections to other programs and ways to try and retain new instruments. |
| Chirality App | Compose the general-purpose scratchpad. Choose the workspace, available instruments and how someone points, tries, compares and keeps work. Workflow is its first instrument. |
| Domain applications | Define objects, calculations, permitted changes and invariants. A standalone host can use selected parts without adopting App or its layout. |
| Program responsible for the work | Resolve references, report live state and enforce the changes, preconditions and recovery it supports. |
| Contained hosts | Choose the launch, sandbox, session admission, model relay and domain authorization. Use the contained contract independently of the desktop. |
| Chirality Library | Supply reusable methods in identifiable editions. A variation belongs to the project that made it. The project can propose it to the Library without changing the original edition. |
| Chirality Root | Maintain coherence and continuously improve the relationships between projects in the Chirality program. Help the owner and agents examine how experience in one project changes what another considers worth doing, how it works and what happens in use. |

A person can keep a comparison, discard the proposed allocation and
share only the question that changed their method. The recipient decides
what to adopt within their authority. The exchange requires neither central
registration nor automatic propagation. Engine can be used independently
of Root.

## 3. Architecture and principles

### Four layers in v0.5.0

1. **Managed harnesses and verified launch.** Optional, unmodified Codex,
   Claude Code and Antigravity runtimes share a managed installation folder.
   The [verified launcher](../crates/anchor/src/lib.rs) runs the file it checked.
2. **Tool plane.** The supplier-facing tool contract is stateless Streamable
   HTTP MCP with JSON responses to POST. The loopback bridge serves in-process
   tools. Standard sessions can also connect directly to external servers.
   The two paths have different authority boundaries (§4).
3. **Harness adapters.** An adapter for each supplier implements the
   core's ports. Standard and contained sessions share adapter code. Contained
   hosts supply their own transport and a single catalog.
4. **Core and optional desktop kit.** A framework-free Rust library exposes
   projects, threads, turns, events, workflows and the person's actions.
   Hosts can compose the Tauri adapter, UI parts and state hooks, or use
   the standard layout.

### Principles for extending Engine

- **Keep the person's indication, the agent's interpretation and permission
  to act distinct.** A selection may be an example. Focus alone grants
  nothing. A proposal may help even when no change is authorized.
- **Preserve the distinctions the work depends on.** A useful reference
  might identify a saved object, a draft, a computed result or a transient
  selection. Some have no durable identity. Carry the owner's meaning and
  limits through the exchange.
- **Make the means replaceable.** Engine may supply an interaction directly,
  through an optional connector, through the host or through a harness.
  Equivalence depends on the use. Reopening three jobs can satisfy a request
  for those jobs. It cannot reproduce a changing filter. A weaker alternative
  needs a fresh choice, even if it gives the same answer today.
- **Let existing instruments do what they already do well.** Prefer the
  smallest useful intervention. Leave people free to use ordinary files,
  a familiar program or a richer supplier capability independently.

### Two possibilities to investigate

A reusable connector supplied by Engine could let a host select and
authorize access to a running program. For instance, a connector could
maintain a LibreOffice UNO connection or speak MCP over stdio with GridCraft
and expose selected operations through `AppTools`. Today
`EngineConfig::external` accepts stateless HTTP servers. A stdio service
cannot be registered there directly. Translating the transport alone
would establish neither the target of an edit nor its safety.

A host could offer a catalog of parts with defined operations, such as
reading a particular result or making a working copy. Engine could let the
agent compose those parts into an instrument and write missing software
where composition falls short. The host protects what must remain true,
such as keeping an issued estimate unchanged when repricing a copy.
A future harness might supply much of this interaction. The trials in §5
should tell us what to build, reuse or stop maintaining.

## 4. Requirements

### How to read the commitments

**Principles** guide choices across implementations. **Established
capabilities** describe what the released product supplies, with the limits
below. **Product intentions** describe outcomes proposed for development.
A **hypothesis** suggests a way to achieve or investigate an outcome.
An **open question** identifies a decision that the evidence cannot yet
settle. An experiment can disprove a hypothesis while leaving the intention
worth pursuing.

### Product intentions for discussion

A host should be able to compose the following capabilities as needed.
The experiments in §5 examine what each would require.

- **INT-01 · Conversation and agency.** Let a practitioner show an example,
  try an interpretation and correct it through the work itself. An agent can
  show where plausible interpretations diverge before applying one more
  widely. Keep a one-off correction local unless the person chooses to
  generalize it. See EXP-01.
- **INT-02 · Shared attention.** Let either participant direct the other
  to the intended work without changing it. Preserve what was indicated
  when the person pointed, including unsaved state where available. Following
  subsequent selections is a separate choice. If the reference expires or
  cannot be resolved, invite a fresh choice. Never silently substitute the
  current focus, a saved copy or another view. See EXP-02.
- **INT-03 · Instruments.** Let hosts reuse Engine-supplied connections and
  interaction parts. A host must be able to tell what can be identified,
  revisited, examined or changed, on what evidence and with what authority.
  Preserve the owning program's conditions and its decision. Distinguish
  a proposed change, an applied one, a refusal and an uncertain outcome.
  See EXP-02.
- **INT-04 · Development through use.** Let the person and agent compose,
  try, inspect and revise a calculation, control or other software in the
  undertaking where the need arises. The host controls where it can run
  and what it can reach. Generating or keeping an instrument confers no
  extra authority. See EXP-03.
- **INT-05 · Continuity.** Let people keep, share and improve the selected
  result, method and instrument independently. When a result is offered
  for reliance, make its actual basis distinguishable from a later
  alternative, including what can no longer be established. Revising a
  method must leave earlier decisions intelligible. A recipient can try a
  variation with another supported harness without the original chat.
  Re-establish live references, capabilities and authority in the receiving
  context. No handoff conveys a session, account or permission. See EXP-01
  and EXP-03.

### Established capabilities and inherited requirements

v0.5.0 shipped with the required pull request checks. Extended release
qualification, including the owner's live desktop sign-in walkthrough
and the revised live Antigravity registration check, remained incomplete
at publication. The [product structure](../execution/PRODUCT_STRUCTURE.md)
identifies the technical contracts and where each is defined.

#### Hosting and lifecycle

- **REQ-001.** The engine is independent of applications and UI frameworks.
  It offers one typed Rust API with generated TypeScript types. Engine and
  interface exchange typed data throughout.
- **REQ-002.** The person chooses a harness for a new thread, then the
  model and settings it offers. A thread keeps its harness and saved
  settings across changes of default and restart. A missing executable,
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
- **REQ-009.** Standard sessions can carry zero or more application tool
  namespaces, direct external servers and Engine's reserved `chirality`
  namespace. Applications cannot claim reserved names. A restricted
  application-catalog launch excludes orchestration. The application and
  its direct server enforce admission, attribution and revocation. Only
  a supporting harness receives a per-session external authentication header.
  Contained sessions carry one host catalog and exclude external servers
  and Engine orchestration.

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
  reach the person through the API. Their answer goes back unaltered.
  Engine never answers on the person's behalf or adds a permission model
  over the supplier's. A contained session ends on a supplier request.
- **REQ-013.** Engine discovers workflows afresh in configured roots and
  the project. The person can inspect name, summary, source and instructions
  and select a workflow for a message. The instructions read for that
  message enter the conversation. A workflow path alone cannot establish
  which text produced a past result.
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
  it observes. A violation ends the session. Engine reserves bounded
  session memory at startup without subsequent capacity growth. Engine supplies
  typed refusals, item classes and one terminal cause with fixed precedence,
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
- **REQ-021.** Each supplier starts in its own process group. When the
  supplier exits or Engine stops it, Engine ends the processes it started
  where the OS permits. On Unix, processes that leave the group escape
  that guarantee.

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

The following are hypotheses to try with practitioners. Start with the
least machinery the question needs. A useful answer can end an experiment
or change which one comes next.

#### EXP-01 · Can a discovery travel without the conversation?

**Hypothesis.** Ordinary files and a project workflow may be enough for
another practitioner to use and improve the distinction the lead discovered.

Keep last week's comparison and the method actually used. Let the lead
adapt a Library workflow in the project and revise the calculation
separately. Give a colleague the chosen artifacts through their usual means
of exchange, without the original chat. Can they tell which result used
the supplied edition, which used the adaptation and what a newer edition
would change?

Let the colleague adopt just the revised question. Can they see that the
old calculation cannot answer it? With another harness and a different
job, can they discover the substitute reviewer exception and return a
variation the lead can try without losing last week's result?

Watch where either person needs the original author to reconstruct an
assumption. If the ordinary exchange suffices, keep it. If an earlier
decision silently acquires the newest method as its apparent basis,
identify what was lost before designing a remedy.

#### EXP-02 · Can the participants act on the same work?

**Hypothesis.** The same interaction for pointing, proposing and inspecting
an outcome may serve a familiar program and a specialist host. What counts
as the same work comes from each owner.

- **A workbook.** Point at a filtered range with unsaved changes, then
  change focus. Add the fourth job from §1. Try naming the original rows
  and reapplying the filter. Ask the agent to point back to the affected
  cells. Repeat with a different connection. Before acting, establish
  whether the view is still available, what access was granted and whether
  the connection sees unsaved work. Try a second workbook outside the
  grant and check that the connection refuses it. A window is one way to
  stage the trial. A host may have no window at all.
- **An estimate.** Give a base, a saved alternative and an unsaved preview
  the same finish date but different staffing requirements. Ask for a new
  alternative incorporating the previewed change. For a host that requires
  a separate Run, confirm that creating the alternative preserves the draft,
  copies the intended inputs and starts no calculation. The finish date alone
  would conceal a copy of the wrong proposal.
- **A model and its rules.** Change a rule pack while a proposed edit
  spans that pack and a pipe model. The selected pipe and model revision
  can still match. Can the host check both preconditions together and
  refuse the whole edit without changing history? After the model changes,
  Stop must still reach the named request and prevent further tool calls
  under that request.

If another input can change between a check and a write, a fresh read
alone cannot guarantee a protected edit. Where that guarantee matters,
offer a proposal or separate copy until the owner can enforce it. Interrupt
an operation and establish what happened from the owning program before
retrying. Discarding an unapplied proposal must preserve intervening human
edits. If the supplier can act outside the connection, limit claims about
control to the actions actually mediated.

#### EXP-03 · Can a useful instrument emerge during the work?

**Hypothesis.** A practitioner can develop a missing instrument with an
agent and judge its usefulness before deciding whether to keep it.

Have the agent rearrange the existing comparison so the lead can move a
review interval and see which other reviews lose cover. Then have the
lead change how overlapping reviews count. Where does a different view
suffice, and where must the calculation or its inputs change? Try the
working instrument immediately on a copy, including an earlier case, an
exception and a case with missing qualifications.

Examine the whole instrument even if each part was trusted. Can a
rearrangement hide the missing qualification? Can the lead see why an
answer changed or why no conclusion is justified? Keep the control while
declining its recommendation. Reopen it with narrower access. Discard
it and check the original work.

If an ordinary worksheet formula serves as well, that finding should change
the proposed investment in software generation. A control that works only
with its author's hidden session state has yet to demonstrate continuity.

### How to judge the experiments

For verification, compare what Engine identifies and reports with the
owning program's actual state, decisions and effects. Compare what each
alternative examined. “No uncovered reviews” may also be the answer
when a replacement read zero jobs.

For validation, have the practitioner compare the outcome with their
usual tools and agent conversation. Which consequential assumption did they catch, what new
question could they investigate, or what better alternative could they
act on? Include the effort of correction, recovery and explanation to
another person. A technically correct exchange can still be of little use.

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
  manager. Engine does not prescribe an application's interface or decide
  its domain rules, adoption policy or release.
- Applications hosted inside another application, or a standalone Engine
  daemon, CLI or network service. The prospect of generating a control
  leaves its execution environment open.
- Unrequested explanations, warnings and disclosures, state words and
  counters the person has to interpret, or requirements, tests and reviews
  about interface wording.
- Hand-shaped data between Engine and interface, product files over about
  600 lines or modules with several jobs. The mechanical size check was
  deferred beyond v0.5.0.

## 8. Design references

- [Product structure](../execution/PRODUCT_STRUCTURE.md) identifies the
  Modules, Interfaces and their technical contracts. [Harnesses](harnesses.md),
  [assignment](assignment.md) and [contained sessions](embedding.md)
  describe supplier behavior, guarantees and limits.
- [T3 Code](https://github.com/pingdotgg/t3code) and the
  [patterns examined here](t3code-patterns.md) inform harness integration
  and conversation design. Chirality 3.0.1 at `cf4653526d2aa24976069275878f4fd4bedd0b9c`
  is a reference for visual language. Chirality App v4 at
  `app-v4/reference-main` and `app-v4/reference-interface` informs §7.
- The App's scratchpad proposal and examples from EPC and SWBPIPE
  inform the trials. These are illustrations, including proposed behavior.
  The Library's [scratchpad discussion](https://github.com/sgttomas/chirality-library/blob/library-v3.10.0/docs/thesis/04_architecture.md#485-a-scratchpad-within-the-application)
  and [example of a check that examined nothing](https://github.com/sgttomas/chirality-library/blob/library-v3.10.0/docs/thesis/08_implementation.md#857-an-experiment-with-the-means-of-examination)
  inform the questions of composition and evidence. These references
  imply no dependency on a particular edition, editor or supplier roadmap.

## 9. Decisions and learning

### What v0.5.0 settled

| Ref | Decision or finding carried forward |
| --- | --- |
| OQ-001 | Codex uses MCP for application tools in standard and contained sessions. An action the supplier never exposes cannot be observed by Engine. |
| OQ-002 | Subagent visibility and Stop depend on what the supplier exposes (REQ-016). |
| OQ-003 | The routing index retains thread identity and assignment relationships. The supplier retains conversation history (REQ-014, REQ-015). |
| OQ-004 | Direct external servers own access enforcement with the application. Antigravity 1.5.22 is refused an authenticated external server because standard sessions can retain headers. A live Codex connection retains its header until unload or restart. |
| OQ-005 | Adapters declare capabilities. Engine supplies queued delivery where mid-turn steering is absent (REQ-011). |

### What remains open

| Ref | Decision and evidence needed | Who decides and when |
| --- | --- | --- |
| OQ-006 | What must travel with a result and a method, and what is better left implicit? Try the handoff in EXP-01 with ordinary files before introducing a new representation. | Engine and App owners with the receiving practitioner, before promising a reusable handoff. |
| OQ-007 | Which operations can be supplied interchangeably? Compare a real connection and an alternative against the same indication, changing inputs, loss of access and interruption in EXP-02. | Engine and the participating host owner, before declaring equivalence or promising protected edits. |
| OQ-008 | Where can newly made software run, what may it reach, and what must travel with it? Examine every access path and reopen the instrument in a fresh workspace in EXP-03. | The host owner decides execution and admission before live use. Engine's owner decides what is reusable before offering a common facility. |
| OQ-009 | Which parts earn a shared implementation? Try a second host or supplier and identify what it can take unchanged, what it must supply and what it would lose. | Engine's owner with the affected projects before committing to a common connector, component or API. |

### How use changes this document

There is a precedent. Experience during the Engine’s
[decomposition](https://github.com/sgttomas/chirality-engine/pull/47)
and [setup](https://github.com/sgttomas/chirality-engine/pull/49) informed
two different improvements to the Library. One changed
[what an examiner looks for](https://github.com/sgttomas/chirality-library/pull/71).
Another changed [what a validator checks](https://github.com/sgttomas/chirality-library/pull/72).
A project can take up either lesson independently.

After a consequential trial, revisit the relevant passage. Identify the
example, what someone discovered and the limits of that evidence. State
which hypothesis held or failed, what is worth keeping and the next
useful question. A proposal becomes an established capability only to
the extent demonstrated.

Engine Agent 0 maintains the account with the owner. Findings can correct
a factual claim or a hypothesis. Changes to purpose, commitments and values
are the owner's decisions. Git preserves the earlier account. Other projects
can examine a finding and take up just the part that helps them.
