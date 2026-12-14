# Chirality Engine toward v1.0

**Working surface · Group 1 proposal · 2026-12-13 · awaiting Ryan's decision**

The decision is whether the [scope](#structured-scope-of-work), [terms](#vocabulary-map-for-this-proposal),
[objectives](#objectives-for-this-proposal) and [signals](#work-and-product-structure-signals)
below faithfully express the accepted product direction, with the
[limits and open choices](#gaps-and-proposed-treatment) shown here.
Confirmation would give Group 2 its basis. It would authorize no implementation.

**Looking up existing work?** Use the [v0.5.0 reference](#v050-reference)
for all existing numbered sections, local scope citations and register mappings.
The unnumbered proposal above that reference is the only candidate.

## Basis and provenance

| Record | Standing |
|---|---|
| [Product requirements](../../docs/PRD.md) | Sole basis, `docs/PRD.md` §§1–9 in [merge 0e08a6c](https://github.com/sgttomas/chirality-engine/commit/0e08a6cd6b8ffda677c50d4229aad2d2f5307334), commit `0e08a6cd6b8ffda677c50d4229aad2d2f5307334`. |
| [PR #98, Checkpoint B](https://github.com/sgttomas/chirality-engine/pull/98) | Ryan wrote “Approved. You may merge it on that basis.” Accepted in full at `9dffa4dddb38b6cec42aa2148f432f44e8076ffd`. Blob `3070771e567560cb8dceb1a007eba078c231bf9f` matches there, at merge and at the baseline below. |
| Boundaries of that decision | Embedded library, typed boundaries, host authority, unchanged contained contract, macOS on Apple silicon primary, one Engine revision per consumer and compatible shared installation layout unless explicitly versioned. §7 exclusions stand. No annex, other project document, implementation plan, particular connector or date entered the basis. |
| Starting point | v0.5.0 at `c453129dd3ef078bbe10ebc1a93c69133d566558` shipped with the required PR checks. Extended qualification was incomplete at publication, including the owner's live desktop sign-in walkthrough and the revised live Antigravity registration check (§4, [#97](https://github.com/sgttomas/chirality-engine/pull/97)). Neither replay nor these proposals close that gap. |
| Commission | #98 stopped at the PRD. Ryan later directed “Go ahead and proceed with the new decomposition after you address those two significant items.” Preparation starts after #103–106 on integrated `d55b5d3b51d7e2e381c4edc24d0d4b0011f95837`. That instruction decides no checkpoint. |
| Method | [software-decomp](https://github.com/sgttomas/chirality-library/blob/ba23c9108b9ddb267ea1fc6ea1c12d5e4368740f/workflows/software-decomp/WORKFLOW.md), Chirality Library `library-v3.11.0` at `ba23c9108b9ddb267ea1fc6ea1c12d5e4368740f`, WORKING_ITEMS. The PR records the owner's words against each examined commit. Each subsequent group starts from the accepted commit. |

### Supporting records and companion inventory

- [#47](https://github.com/sgttomas/chirality-engine/pull/47) records v0.5.0 Group 1 at
  `edc0abcc84b7ad7847323ccedf6303fd18ce7bbf` and Groups 2 and 3 at
  `cbd5b2e48cc67fb2fec1ac907c2b3cdfff008918`. Its package matches merge
  `71cca8f30e5b4326037264a2976c78d9a464aae0`. [#49](https://github.com/sgttomas/chirality-engine/pull/49)
  set up the localities (head `b994b6f679ff254209832f66780fdef3972d5e4c`,
  merge `46d624e2b4a8091fabd99d6266f356767b11324d`). The reference below
  retains subsequent clarifications from #76–78. The old opening description
  of unfinished review was stale.
- In `execution/_Decomposition/`, this document is the working surface.
  [ScopeLedger.csv](ScopeLedger.csv) (scope and homes),
  [Deliverables.csv](Deliverables.csv) (work and coverage) and
  [ContextBudgetQA.csv](ContextBudgetQA.csv) (size and risk) remain the
  authoritative companion registers **for existing work**. The proposal's
  tables hold the new normalization pending structural decisions.
- Current code, [product structure](../PRODUCT_STRUCTURE.md), local contracts,
  gate and §8 references inform feasibility and interpretation only. This
  includes the [embedding example](../../README.md#using-the-parts-in-an-application),
  [supplier](../../docs/harnesses.md), [assignment](../../docs/assignment.md)
  and [containment](../../docs/embedding.md) accounts and
  [T3 patterns](../../docs/t3code-patterns.md). External design precedents
  in §8 supply no requirements or evidence of adoption.

## Vocabulary Map for this proposal

| CanonicalTerm | Synonyms | Notes |
|---|---|---|
| Host | embedding application | App owns its scratchpad. An independent domain host can use Rust alone. Either chooses the experience and permitted operations (§§1–2). |
| Owning program | connected application, work owner | Defines objects, revisions, effects and durable evidence. It may itself be the host (§2, INT-05). |
| Harness | supplier runtime | Runs the agent. Its adapter exposes checked capabilities through typed ports (§3, INT-01). |
| Minimum Version | compatibility floor | Oldest permitted release. The Tested Version is the reference for observations and recordings (REQ-003, REQ-020). |
| Standard session | ordinary host integration | Includes restricted Claude Code launch. A contained session instead takes host launch and transport under IF-14 (REQ-009, REQ-017). |
| Conversation destination | intended conversation | Host, project and thread together. A turn is a bounded exchange there. A thread ID grants no access (§3). |
| Workflow | chosen method | Inspectable instructions supplied with a message. A history path identifies the workflow without recovering old text (REQ-013). |
| Instrument | host interaction surface | Workflow is App's first. A custom control may expose an operation under host rules (§2, INT-04). |
| Interaction | shared attention | Participants direct each other to work and inspect the answer in context. Control invokes an operation and establishes its effect (§2). |
| Work reference | indicated target | What the owning program can distinguish at indication time. A saved version, live draft, view, fixed selection and reapplied filter can differ (§3, EXP-02). |
| Basis of a result | inputs actually used | May include instructions and several revisions. An artifact identifies neither a grant nor a live session (INT-05). |
| Connection | route to the program | A connector is one possible implementation. A host tool or supplier facility may provide only part of the interaction (§3). |
| Capability | supported action | Supplier support, current connection availability and permission here are separate questions (§3). |
| Application operation | domain action | The owner defines semantics and preconditions. A tool is a callable way to expose one (§2). |
| Bridge | loopback MCP endpoint | Mediates calls under the caller's active turn lease. Direct external servers receive calls independently (REQ-008, REQ-009). |
| Admission | acceptance for execution | Distinct from proposing an act, consenting to it and observing its effect. Host custody survives loss of the caller (REQ-018, INT-03). |
| Stop | turn interruption | Ends further bridge authority for that turn. Operation cancellation and reversal require separate support (§2). |
| Assignment | delegation to another thread | Separate from a supplier's native subagent, whose visibility and control depend on the supplier (REQ-015, REQ-016). |

## Structured scope of work

The 135 items include 85 inherited obligations, 22 intended outcomes,
16 exclusions and 12 open choices. Of the 67 previous IDs, 53 recur here
and 14 remain in the existing records only. All 82 additional IDs describe
clauses of the accepted text, including the splits of prior rows.

Every scope SourceRef below resolves in the accepted PRD. Goals are in §1,
scenarios in §5 and OQs in §9. The last column maps each IN item to
an objective. A dash means no production mapping.

- **IN** preserves a requirement or constraint, or, in the separate direction
  table, describes an intended outcome for standard sessions. A direction
  is a basis for proposals, without a claim that it ships or a commitment
  to deliver a mechanism.
- **OUT** marks an excluded responsibility or form. **TBD** reserves a
  choice. A trial is a way to gather evidence, never a product commitment.
- Earlier IDs keep their subject. Where a compound row needed separating,
  its principal obligation keeps the ID and additional clauses start at
  SOW-068. The [continuity notes](#identity-and-continuity) account for
  prior rows outside this normalization.

### IN · Embedded use, conversation and continuity

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-009 | IN | The core owns projects, threads, turns, numbered events, workflows and the person's actions. | REQ-010 | OBJ-004 |
| SOW-140 | IN | Reach every harness through the same core ports without a core dependency on an adapter. | REQ-010 | OBJ-004 |
| SOW-010 | IN | Offer one framework-free typed Rust API independent of any application. | REQ-001, Goal 3 | OBJ-010 |
| SOW-068 | IN | Generate TypeScript types from that API and keep Engine–interface exchange typed throughout. | REQ-001 | OBJ-010 |
| SOW-011 | IN | Let the person choose a new thread's harness and offered model and settings. | REQ-002 | OBJ-004 |
| SOW-141 | IN | Retain the thread's harness and saved settings through restart and default changes. | REQ-002 | OBJ-004 |
| SOW-069 | IN | Never save or restore Claude Code's Full access selection. | REQ-002 | OBJ-004 |
| SOW-070 | IN | Isolate missing executables, sign-in needs and startup failures to the affected harness. | REQ-002 | OBJ-004 |
| SOW-012 | IN | Number events and position snapshots and thread reads so a gap can be repaired by rereading. | REQ-014 | OBJ-004 |
| SOW-071 | IN | Apply every event after the read position even when Codex history overlaps later events. | REQ-014 | OBJ-004 |
| SOW-013 | IN | Keep durable history with the supplier. Native adapters load it on open and keep live conversation in memory. | REQ-014 | OBJ-004 |
| SOW-014 | IN | Rediscover workflows in configured roots and the project on request. | REQ-013 | OBJ-008 |
| SOW-072 | IN | Let the person inspect name, summary, source and instructions before selecting a workflow for a message. | Goal 2, REQ-013 | OBJ-008 |
| SOW-073 | IN | Send the instructions read for that message. | REQ-013 | OBJ-008 |
| SOW-074 | IN | Identify the workflow by path in history without treating today's file as the previous instructions. | REQ-013 | OBJ-008 |
| SOW-015 | IN | Pass supplier approvals and questions to the person unchanged in standard sessions and carry their own answers back unchanged. Engine never answers for them. | REQ-012 | OBJ-008 |
| SOW-016 | IN | Identify the harness by `Harness` and declared capabilities in public operations. Offer actions according to that declaration. | REQ-010, REQ-011, OQ-005 | OBJ-004 |
| SOW-075 | IN | Reject undeclared actions, including unsupported attachments and mentions, before supplier dispatch. Fabricate no event. | REQ-011 | OBJ-004 |
| SOW-017 | IN | Without mid-turn steering, hold waiting messages in Engine memory for ordered delivery as separate turns. Expose that waiting list. | REQ-011, OQ-005 | OBJ-004 |
| SOW-033 | IN | Support assigning work on eight of nine ordered harness pairs. Let an agent message another thread, list and read threads, receive a report and close an assignment. | REQ-015, scenario 4 | OBJ-008 |
| SOW-034 | IN | Start no recipient above the assigner's demonstrated ceiling. Any increase requires the supplier's request to the person. | REQ-015, scenario 4 | OBJ-008 |
| SOW-076 | IN | For an Antigravity recipient require Full access on Codex or an explicit confirmed Full access turn on Claude Code. Refuse Antigravity to itself. | REQ-015 | OBJ-008 |
| SOW-035 | IN | Retain thread identities and assignment relationships in the routing index while the supplier retains the messages. | OQ-003, REQ-014 | OBJ-008 |
| SOW-077 | IN | Allow the person to open, address and stop either thread. | Scenario 4 | OBJ-008 |
| SOW-037 | IN | Show, follow, read and stop native subagents where exposed by Codex and Claude Code. Antigravity exposes parent activity and the tool call without independent read or Stop. | REQ-016, OQ-002 | OBJ-008 |
| SOW-043 | IN | Allow a fork where supported. | Scenario 4, REQ-011 | OBJ-008 |
| SOW-078 | IN | Let the person inspect changes as a diff. | Scenario 4, §2 | OBJ-008 |

### IN · Supply and lifecycle

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-018 | IN | Offer desktop install, cancel, update and rollback of optional official runtimes. | REQ-003 | OBJ-005 |
| SOW-142 | IN | Download only on request, with no bundling or PATH search. | REQ-003, §3 | OBJ-005 |
| SOW-019 | IN | Verify each unmodified release by checksum and version probe. | REQ-003, §3 | OBJ-005 |
| SOW-020 | IN | Report each Minimum and Tested Version in the snapshot. | REQ-003 | OBJ-005 |
| SOW-079 | IN | Block below-minimum install, promotion, restore and start. Mark an active such version incompatible. | REQ-003 | OBJ-005 |
| SOW-080 | IN | Preserve the working installation after failure or cancellation. | REQ-003 | OBJ-005 |
| SOW-081 | IN | Keep running sessions on their version while new native sessions use the promoted version. | REQ-003 | OBJ-005 |
| SOW-082 | IN | Move the shared Codex process only when idle and offer Apply for a pending restart. | REQ-003 | OBJ-005 |
| SOW-021 | IN | Keep the shared installation layout IF-04 compatible across revisions unless explicitly versioned. | §6 | OBJ-005 |
| SOW-022 | IN | For every Engine launch use Anchor to check the digest and execute the same file. Fail with a typed error if identity cannot be established. | REQ-004 | OBJ-005 |
| SOW-024 | IN | Leave profiles and authentication with suppliers, including reuse of valid profiles across restarts. Engine never enters, reads or stores supplier credentials. | REQ-005 | OBJ-005 |
| SOW-083 | IN | Offer supplier sign-in, cancellation and renewal from the desktop, including renewal from an open project. | REQ-005, scenario 1 | OBJ-005 |
| SOW-025 | IN | Permit unmanaged `path_override` for a Rust host only, outside the standard interface. | REQ-006 | OBJ-005 |
| SOW-026 | IN | Start each supplier in its own process group. On exit or shutdown end it before reaping where supported. Unix processes leaving the group escape that guarantee. | REQ-021 | OBJ-005 |
| SOW-084 | IN | Keep the shared app-server running when stopping one Codex turn. | REQ-021 | OBJ-005 |
| SOW-042 | IN | With any harness alone, support first use through progress, cancel and retry, sign-in, project creation and a reply. | Scenario 1 | OBJ-005 |
| SOW-143 | IN | Recover threads under their original projects after quit. | Scenario 1 | OBJ-005 |

### IN · Tool calls and authority

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-027 | IN | Serve application tools to all three harnesses in both modes through stateless Streamable HTTP MCP, POST with JSON responses, without SSE or stdio child servers. | REQ-007, OQ-001 | OBJ-006 |
| SOW-028 | IN | Bind the loopback bridge bearer privately to one supplier process or session, comparing it in constant time. | REQ-008 | OBJ-006 |
| SOW-144 | IN | Exclude the bearer from formatting, serialization, logs and Engine persistence. | REQ-008 | OBJ-006 |
| SOW-085 | IN | Permit discovery before a prompt. | REQ-008 | OBJ-006 |
| SOW-145 | IN | Admit a call only under the caller's own active turn lease. | REQ-008 | OBJ-006 |
| SOW-066 | IN | Withdraw bridge call authority on Stop, completion and shutdown even if the supplier retained registration data. | REQ-008, OQ-004 | OBJ-006 |
| SOW-086 | IN | Bound payloads, concurrency, time and encoding memory at the bridge. | REQ-008 | OBJ-006 |
| SOW-087 | IN | Refuse reuse of an admitted request ID on the same server by that caller. | REQ-008 | OBJ-006 |
| SOW-088 | IN | Permit the host to inspect raw call arguments. | REQ-008 | OBJ-006 |
| SOW-029 | IN | By default allow zero or more application namespaces, direct external servers and reserved Engine orchestration in standard sessions. Reject application claims on reserved names. | REQ-009 | OBJ-006 |
| SOW-030 | IN | Connect standard harness sessions directly to compatible external servers. The application and server enforce admission, attribution and revocation independently of Engine Stop. | REQ-009, OQ-004, §2 | OBJ-006 |
| SOW-089 | IN | Send no authentication header for an unauthenticated server. | REQ-009 | OBJ-006 |
| SOW-090 | IN | Refuse an authenticated server before requesting a header or launching a supplier without `external_mcp_auth`, including Antigravity 1.5.22 with header retention. | REQ-009, OQ-004 | OBJ-006 |
| SOW-091 | IN | Account for a live Codex connection retaining its header until unload or restart. | OQ-004 | OBJ-006 |
| SOW-092 | IN | Limit `ToolPolicy::ApplicationCatalog` to Claude Code with a host catalog. Exclude orchestration and reject any external server in that configuration. | REQ-009 | OBJ-006 |
| SOW-146 | IN | Keep named Antigravity agent selection independent of the restricted launch policy. | REQ-009 | OBJ-006 |
| SOW-031 | IN | Deliver each admitted application bridge call to its handler with project, thread and turn. | REQ-018 | OBJ-006 |
| SOW-093 | IN | Keep catalog, per-invocation read and change authority and outcomes with the host. | Goal 6, REQ-018 | OBJ-006 |
| SOW-094 | IN | Keep admitted work in host custody if the caller disappears. Stop cannot undo an edit. | REQ-018, §2 | OBJ-006 |

### IN · Containment, embedding and evidence

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-023 | IN | Allow verified launch under the contained host's own OS restrictions. The host supplies launch and the session cannot certify how it happened. | §2, REQ-004, REQ-017 | OBJ-007 |
| SOW-038 | IN | Enforce one host catalog for observed activity on each harness. Exclude external servers and Engine orchestration. | REQ-009, REQ-017 | OBJ-007 |
| SOW-039 | IN | Share adapters between standard and contained sessions, allowing contained use over the host's own transport without the desktop assembly. | §2, §3, §6, REQ-017 | OBJ-007 |
| SOW-095 | IN | Leave sandbox, relay, session admission and domain authority with the contained host, including controls outside the session. | §2, §4, §7 | OBJ-007 |
| SOW-096 | IN | End a contained session when the supplier makes a request to its client or when Engine observes a policy violation or unrecognized tool activity. | REQ-012, REQ-017 | OBJ-007 |
| SOW-147 | IN | Distinguish actual supplier offers from bridge admission and unobservable activity. | REQ-017, OQ-001, scenario 3 | OBJ-007 |
| SOW-097 | IN | Reserve fixed capacities at startup and charge dynamic buffers against a bound computable before startup. | REQ-017 | OBJ-007 |
| SOW-098 | IN | Supply typed refusals and item classes. | REQ-017 | OBJ-007 |
| SOW-099 | IN | Expose one terminal cause with fixed precedence, readable after close. | REQ-017, scenario 3 | OBJ-007 |
| SOW-100 | IN | Preserve IF-14 across all standard-session intentions and trials. A new supplier feature confers no contained authority. | §4, scenario 3 | OBJ-007 |
| SOW-040 | IN | Carry one Tauri `engine:<method>` command per IPC-callable operation and use the marked event channel for subscription. | REQ-019 | OBJ-010 |
| SOW-041 | IN | Let hosts compose selected parts and independent conversations using only public operations and state. StandardLayout composes the same parts. | REQ-019, §2, scenario 2 | OBJ-010 |
| SOW-101 | IN | Offer state and hooks without CSS. | §2 | OBJ-010 |
| SOW-148 | IN | Allow Rust use without a desktop interface. | §2, Goal 3 | OBJ-010 |
| SOW-102 | IN | Support separate application repositories pinning one Engine revision across crates and interface package without a registry. Contained hosts may take only needed parts. | §6 | OBJ-010 |
| SOW-044 | IN | Exercise each real harness at its Tested Version with a scratch profile and local stub model. | REQ-020 | OBJ-009 |
| SOW-045 | IN | Compare recordings at each reference version with runtime exercises, including failure, interruption and restart. | REQ-020, scenario 5 | OBJ-009 |
| SOW-103 | IN | Replay Engine-produced data in interface tests. | REQ-020 | OBJ-009 |
| SOW-104 | IN | Distinguish replay, runtime exercises and owner sign-in. Control replay cannot establish browser handoff or authenticated use. | REQ-020 | OBJ-009 |
| SOW-046 | IN | Keep product files within about 600 lines. | Goal 5, §7 | OBJ-010 |
| SOW-149 | IN | Keep modules single-purpose with typed boundaries. | Goal 5, §7 | OBJ-010 |
| SOW-049 | IN | Keep macOS on Apple silicon primary with seams for Windows and Linux to follow without redesign. | §6 | OBJ-010 |

### IN · Direction for standard sessions

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-105 | IN | Let hosts discover useful new supplier interactions through the same typed operations after verifying support. Other harnesses can retain their present capabilities. | INT-01, Goal 4 | OBJ-004 |
| SOW-106 | IN | Keep supplier capability, connection capability and current host permission distinct. Refuse an unavailable operation even if still listed. | §3, INT-01 | OBJ-004 |
| SOW-107 | IN | Allow part of an interaction to be replaced independently while retaining the other parts and their grants. Adding read access must never extend write access. | §3, Goal 4 | OBJ-004 |
| SOW-108 | IN | Judge equivalence for the particular use by what was examined, what could change and what is recoverable. Keep an existing route when equally effective. | §3, §5 useful evidence, OQ-009 | OBJ-004 |
| SOW-109 | IN | Let either participant point to work and the other inspect the answer in context, with the host choosing how to ask and where to show it. | INT-02, §2, Goal 1 | OBJ-011 |
| SOW-110 | IN | Keep the intended host, project and thread paired with the work the owning program identified through the exchange. | INT-02, §2 | OBJ-011 |
| SOW-111 | IN | Keep a question and selection at source until the destination is clear. Require a verified caller, authorized source and permitted destination before admission. | INT-02, §3 | OBJ-011 |
| SOW-112 | IN | Preserve the indication at the time where available. Require a separate choice to follow later selections. | INT-02 | OBJ-011 |
| SOW-113 | IN | On expiry of either reference ask for a fresh choice. Never silently substitute focus, active thread or saved state. | INT-02 | OBJ-011 |
| SOW-114 | IN | Allow hosts to expose operations through reusable connections subject to both host and owning program limits. | INT-03, §2 | OBJ-012 |
| SOW-115 | IN | Distinguish gesture and interpretation from authority. For a person's control the host identifies the caller and checks current authority with the program, without a turn lease. | §2, INT-03 | OBJ-012 |
| SOW-116 | IN | Carry the intended target and the owner's applicable preconditions with an operation, preserving distinctions such as draft versus saved state. | INT-03, §3 | OBJ-012 |
| SOW-117 | IN | Report what was proposed, attempted, applied, refused or uncertain, distinguishing confirmed failure from lost confirmation. | INT-03, §1 example | OBJ-012 |
| SOW-118 | IN | Offer Stop for the intended operation where identifiable and supported by the program. | INT-03, §2 | OBJ-012 |
| SOW-119 | IN | Allow inspection of actual effects before retrying an uncertain operation. | INT-03 | OBJ-012 |
| SOW-120 | IN | Never revive an expired turn lease by accepting a proposal. Any later execution needs current authority for its route. | §2, INT-03 | OBJ-012 |
| SOW-121 | IN | State the limits of mediation. Any exclusive-control claim requires the host to constrain independent write paths too. | §3 | OBJ-012 |
| SOW-122 | IN | Let a host reuse an operation from conversation, an instrument or a custom control, including one authored by an agent. | INT-04 | OBJ-013 |
| SOW-123 | IN | Leave execution location and reach to the host. Generating a control adds no authority. | INT-04, §7 | OBJ-013 |
| SOW-124 | IN | Let a host refer to the work and inputs actually used where known. Distinguish that basis from current state and expose what cannot be resolved. | INT-05, §3 | OBJ-014 |
| SOW-125 | IN | Leave durable evidence with the owning application. | INT-05 | OBJ-014 |
| SOW-126 | IN | Resolve live references, capabilities and access afresh on harness handoff. Transfer no account, permission or session through an artifact reference. | INT-05 | OBJ-014 |

### OUT · Exclusions

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-051 | OUT | Taking over application experience, domain rules, authorization or release. | §2, §7 | — |
| SOW-052 | OUT | Compatibility shims or deprecated forms across revisions. The IF-04 layout constraint still applies. | §6 | — |
| SOW-053 | OUT | Proxying direct external server calls through Engine. | §2, OQ-004 | — |
| SOW-054 | OUT | Unsolicited explanations, warnings or disclosures. | §7 | — |
| SOW-055 | OUT | A second supplier conversation store or general records ledger. | §7 | — |
| SOW-056 | OUT | Adding a permission or trust model over the supplier's. | §7, REQ-012 | — |
| SOW-057 | OUT | State words or counters the person has to interpret. | §7 | — |
| SOW-058 | OUT | Requirements, tests or reviews about interface wording. | §7 | — |
| SOW-059 | OUT | Hand-shaped data between Engine and interface. | §7 | — |
| SOW-060 | OUT | Workflow stages, declared position or staleness tracking. Checking a revision for a particular act remains possible. | §7 | — |
| SOW-061 | OUT | Standalone Engine daemon, CLI or network service. | §7 | — |
| SOW-062 | OUT | Hosting one application inside another. | §7 | — |
| SOW-127 | OUT | A universal document model or editing vocabulary. | §7 | — |
| SOW-128 | OUT | A universal renderer or window manager. | §7 | — |
| SOW-129 | OUT | An Engine runtime for generated controls. | §7 | — |
| SOW-130 | OUT | Engine assuming the host's OS containment responsibility. | §7 | — |

### TBD · Choices and their owners

The first four questions remain with the contained host under §2. The
[existing contract](../PKG-06/DEL-06-01/ScopeOfWork.md) identifies them
in row order as TBD-001 through TBD-004 (REQ-010, AC-007). The current
[embedding account](../../docs/embedding.md) leaves all four open.
Continue present bounded decoding and host responsibilities. No choice here
can change IF-14 without a separate decision.

| ScopeItemID | Status | Statement | SourceRef | Objective |
|---|---|---|---|---|
| SOW-063 | TBD | Who performs any whole-frame lexical prescan before parsing, including size, UTF-8, duplicate keys and precision loss? | §2 Contained hosts, REQ-017 | — |
| SOW-064 | TBD | Who provides a tool endpoint reachable in a deny-by-default sandbox with host-supplied bearer? | §2 Contained hosts, REQ-008 | — |
| SOW-065 | TBD | Does Engine have any part in inspecting offers the supplier sends its model? | §2 Contained hosts, REQ-017 | — |
| SOW-131 | TBD | Must the host demonstrate sealed Anchor launch for IF-14 or answer for launch behind its own transport? | §2 Contained hosts, REQ-017 | — |
| SOW-132 | TBD | What references can survive a conversation? Engine and App owners decide before promising resumption elsewhere. | OQ-006 | — |
| SOW-133 | TBD | What can a live connection identify, follow and safely change, including after capability loss? Engine and host owners decide before live control or protected edits. | OQ-007 | — |
| SOW-134 | TBD | What may a composed control execute? The host decides before live use. | OQ-008 | — |
| SOW-135 | TBD | Which reusable composition facilities should Engine supply? Engine's owner decides. | OQ-008 | — |
| SOW-136 | TBD | When may a supplier facility replace an Engine part? Engine's owner and the consumer decide before equivalence or retirement claims. | OQ-009 | — |
| SOW-137 | TBD | How are destination choice, caller and source verification and withdrawal established across hosts? Engine and participating application owners decide before incoming questions. | OQ-010 | — |
| SOW-138 | TBD | Who executes after a turn and how can the person cancel or establish the outcome? Engine and host owners decide before delayed actions or cancellation promises. | OQ-011 | — |
| SOW-139 | TBD | Which connections should Engine maintain? Engine's owner and consuming applications decide before committing to a program. | OQ-012 | — |

## Objectives for this proposal

The scope tables map IN items to these objectives. All eleven objectives
lack successor Deliverable mappings pending Group 2. These are success
conditions, with no claim of a passing result.

| ObjectiveID | Observable outcome | Notes |
|---|---|---|
| OBJ-004 | Run the same operations across harnesses. Discover real differences, refuse unavailable actions and preserve the rest of the exchange when one capability changes. | Goal 4, INT-01. Compare replacement only for the guarantees in use. |
| OBJ-005 | Each harness alone carries a person from first install to a reply and restart. Update, rollback and cancellation preserve running work and verified identity. | Scenario 1. Live owner evidence remains distinct. |
| OBJ-006 | A separate domain host uses its tools on each harness with correct project and turn, retains admitted work and sees new bridge calls refused after Stop. Direct and restricted routes observe their own limits. | Scenario 2, REQ-008, REQ-009, REQ-018 |
| OBJ-007 | Under host restrictions each harness admits only catalog work on the shared stack. Observe refusal, termination, revocation, cause after close and the memory bound. | Scenario 3 under unchanged IF-14 |
| OBJ-008 | A chosen workflow reaches the conversation. Answer a request, examine a diff, fork where available, exchange work and reports on permitted pairs and observe refusal at an unprovable ceiling. | Goal 2, scenario 4 |
| OBJ-009 | Compare recordings with Tested Version runtime behavior and interface data with Engine output, including interruptions and restart. Identify what still requires sign-in. | Scenario 5 |
| OBJ-010 | An independent consumer uses one revision through typed boundaries and composes selected parts without StandardLayout. Product files remain small and responsibilities separate. | Goals 3 and 5, scenario 2, §§6–7 |
| OBJ-011 | Only the authorized conversation receives the indication. The other participant can inspect that work in context or must choose again if a reference lapses. | INT-02, Goal 1 |
| OBJ-012 | Compare authorized target, preconditions and reported effect with the owning program. After interruption a person can distinguish known effects from uncertainty before retry. | INT-03, §5 useful evidence |
| OBJ-013 | For the same permitted operation, changing controls preserves the affected objects, qualifications and results. A narrower grant still excludes the forbidden edit. | INT-04, EXP-03 as a possible comparison |
| OBJ-014 | Distinguish original inputs from changed or missing sources on handoff. The receiving harness must establish its own access. | INT-05, EXP-01 as a possible comparison |

## Work and product structure signals

### Work suggested by the basis

| Concern | What has to be understood together | SourceRef |
|---|---|---|
| Supplier access | Real versions, acquisition, launch identity, startup, profile ownership and failure isolation | §3 layer 1, REQ-002–REQ-006, REQ-021 |
| Conversation | Capability discovery, workflow selection, supplier requests, ordered updates, assignment and access ceilings | REQ-010–REQ-016, INT-01 |
| Application operations | Attribution, lease lifetime, direct routes and host custody of effects | §2, REQ-007–REQ-009, REQ-018 |
| Containment | Observed activity, host restrictions, bounds and one terminal outcome | REQ-017, scenario 3 |
| Independent embedding | Typed exchange, selective composition and adoption at one revision | REQ-001, REQ-019, §6 |
| Shared attention | Routing a question and resolving indicated work despite changes of focus or availability | INT-02, OQ-010 |
| Control and composition | Per-route grants, preconditions, effects and recovery across controls | INT-03, INT-04, OQ-007, OQ-008, OQ-011 |
| Continuity and substitution | Input identity, changed sources and which guarantees remain when a participant or connection changes | INT-01, INT-05, OQ-006, OQ-009, OQ-012 |
| Evidence | Compare supplier observations and owning program results with what a person or host could inspect and recover | REQ-020, §5 |

### Structure stated or observed

The PRD describes four layers in v0.5.0. The following implementation
observations refer to the integrated baseline in the basis table and
[PRODUCT_STRUCTURE.md](../PRODUCT_STRUCTURE.md) §§1–4 (PS). Existing IDs
identify evidence only.

| Signal | Observation | SourceRef |
|---|---|---|
| Runtimes | Host process with embedded Rust and optional Tauri and UI. Separate supplier processes, shared Codex app-server, native Claude Code and Antigravity sessions. A connected program could originate an exchange. No new process or channel is selected. | §§1–3, REQ-021, PS §§1–2 |
| Public contracts | One public Rust surface, generated TypeScript, typed commands and marked events, selectable UI and state exports. The core calls inward-facing ports without an adapter dependency. | REQ-001, REQ-010, REQ-019, IF-03, IF-07, IF-08, IF-13, IF-17, `crates/core/Cargo.toml` |
| External parts | Suppliers own wire behavior, profiles, history and release channels. Minimum and Tested Versions currently coincide for Codex 0.174.0, Claude Code 2.1.337 and Antigravity 1.5.22. Applications own shells, desktop services, domain rules and adoption. | §§2–3, §6, IF-09, IF-11, IF-12, IF-15, IF-16, `crates/install/src/versions.rs` |
| Trust boundaries | Verified executable identity, supplier prompts, assignment ceilings, loopback bearer and caller lease, independent direct servers and host-admitted work have different lifetimes. A human control would require its own current authority. | §2, REQ-004, REQ-008, REQ-009, REQ-012, REQ-015, REQ-018, IF-01, IF-06, IF-10 |
| Contained boundary | Host transport, sandbox, launch and relay. Shared types, adapters and bridge, with a bounded event ring in place of the desktop store and numbered stream. No session certification of launch or visibility into unexposed supplier acts. | §2, §4, OQ-001, IF-14, `docs/embedding.md` |
| Stored forms | Shared managed folder and version leases across revisions. Private routing index and saved thread choices alongside supplier-owned history. Workflow paths cannot recover changed instructions. The PRD specifies no general durable reference format. | §6, REQ-002, REQ-013, REQ-014, OQ-003, IF-04, `docs/assignment.md` |
| Existing parts | External runtimes MOD-06, Anchor MOD-01, core MOD-02, bridge MOD-07, adapters MOD-09, installs MOD-08, desktop assembly MOD-10, Tauri MOD-04 and interface MOD-05. PS records no dependency departure. The historical work cycle between DEL-02-01 and DEL-04-03 concerns the shared port decision, separate from Module dependencies. | PS §§1, 3, `crates/engine/src/lib.rs`, local needs |
| Prior contention | Core types and ports, shared adapter files, generated command and binding files, replay data, manifests and lockfiles had multiple writers. PS records coordination sites, without a count of actual merge conflicts. | PS §3, Treatments and Shared things |
| Former duplication | The separate assignment queue, Codex-only contained engine, temporary hooks and hand-maintained command lists are historical. PS records no remaining staged second implementation. Retired MOD-03, IF-02 and IF-05 stay reserved. | PS §§2–4, IF-07, `docs/embedding.md`, existing §8 |
| Unspecified structure | No accepted inbound transport, destination association, connector inventory, protected-write mechanism, generated-control platform or new storage contract. No dependency or consumer adoption follows from the examples. | §§2–3, §§7–9 |

## Gaps and proposed treatment

### Identity and continuity

The previous ledger has 67 distinct IDs, with SOW-066 and SOW-067 between
SOW-032 and SOW-033. Preserve all of them and OBJ-001 through OBJ-010.
The following dispositions distinguish existing accountability from the
product basis for this proposal.

| Prior references | Proposed treatment |
|---|---|
| SOW-001–SOW-008, OBJ-001–OBJ-003 | Preserve completed pilot identities and exclusions under PS §3. Recent gate changes are supporting conditions only. |
| SOW-009–SOW-031, SOW-033–SOW-035, SOW-037–SOW-046, SOW-049, SOW-051–SOW-066, OBJ-004–OBJ-010 | Retain the corresponding subjects above at current PRD limits. Existing source mappings remain readable in the register. One-time migrations such as removal of Codex dynamic tools and the separate embedded engine have already occurred. |
| SOW-032, SOW-036, SOW-067 | Preserve native subagent tool inheritance, nested assignment attribution and per-tool approval commitments in DEL-05-02 and DEL-02-04. #47 explicitly made SOW-067 IN. The new PRD does not independently specify these mechanisms. Keep their existing checks without inferring new grants or recasting them as new product work. |
| SOW-047, SOW-048 | Single IPC declaration and native build boundaries remain established means under DEL-07-01 and DEL-01-04. Preserve the contracts without deriving fresh gate work from Goals 3 and 5. |
| SOW-050 | Historical exclusion of Windows and Linux qualification for v0.5.0. §6 retains platform seams under SOW-049 and sets no new qualification date. |

**Proposed reading of changed statements.** Earlier summaries of saved settings,
all-pair assignment and fixed memory (SOW-011, SOW-033, SOW-038) yield to
REQ-002, REQ-015 and REQ-017 for this proposal. The [assignment scope](../PKG-02/DEL-02-04/ScopeOfWork.md)
AC-001 already distinguishes eight successes from refusals. Keep the fixed
reservations and total bound of IF-14. SOW-097 describes the PRD floor.
DEL-06-01 AC-001 and VER-001 retain their startup reservation and growth
checks even below the aggregate bound. The retained-bearer constraint in
SOW-066 spans bridge revocation and the direct-header restrictions now
separated in SOW-090–SOW-091. The release-era deferral in §7 describes timing.
[DEL-01-04](../PKG-01/DEL-01-04/ScopeOfWork.md) and #104 now enforce 600 lines
for covered sources. None of these readings retires an existing criterion.

**Description needing correction.** PS §2 describes IF-06 as served to
“every standard session”. REQ-009 excludes orchestration under Claude Code's
restricted application catalog. [Session startup](../../crates/adapters/src/harness/start.rs)
selects application tools alone and the [offer test](../../crates/engine/src/testkit/restricted_offer.rs)
distinguishes both policies. Propose qualifying the IF-06 description to
default standard sessions in a separately authorized correction. Keep
SOW-092 and the existing restriction. No Interface changes here.

### What would resolve the open product choices

The following are possible comparisons from §5, outside the scope item
count. Begin with existing means. For any trial compare the actual target,
coverage and effect with the owning program. Zero rows read cannot establish
that three rows matched. Judge whether the person can direct attention,
inspect and recover, and whether a host can change suppliers without losing
guarantees. No trial result or authorization to run it is implied.

| SourceRef | Evidence to seek and limits to preserve | Open items |
|---|---|---|
| EXP-01, INT-01, INT-05 | Compare saved revisions with a workflow, check originals and reopen a separate result. Replace the workflow at its path, remove a source and try a different harness without prior conversation access. Separate recoverable inputs from unknown history. | OQ-006, SOW-132 |
| EXP-02, INT-02 | Compare fresh destination choice with a previous association across two hosts, several threads, focus changes, closure and revocation. Check for premature disclosure and rejected unauthorized callers, including attempts to start turns. | OQ-010, SOW-137 |
| EXP-02, INT-01, INT-02 | Compare fixed rows with a reapplied filter, saved with unsaved state and allowed with out-of-grant work. Substitute only the read, disconnect highlighting and try a stale listing. Compare refusal with reopening and identify independently reachable paths. Compare reuse and residual work across hosts. | OQ-007, OQ-009, OQ-012, SOW-133, SOW-136, SOW-139 |
| EXP-02, INT-03 | Change a contributing input, rule pack or grant after a turn. Compare fresh host action with a new turn, decline, interrupt and inspect before retry. Rereading alone cannot protect a write. Compare proposal or copy where write-time enforcement is absent. Test draft identity independently of equal results and separate creation from calculation. | OQ-007, OQ-011, SOW-133, SOW-138 |
| EXP-03, INT-04 | Compare available routes for the same operation under narrowed access. Separate rearranging existing controls from new code or domain calculation. Keeping a control confers no permission to run it later. | OQ-008, SOW-134, SOW-135 |

### Decision requested

Confirm or correct this Group 1 basis, classification, vocabulary, objectives
and signals together. In particular, retain existing contracts at their own
sources, carry the five intentions as conditional direction for standard
sessions and leave the experiments exploratory. Keep the seven product
questions and four contained-host choices open. Structural proposals,
coverage and examination await a recorded decision on this commit.

---

## v0.5.0 reference

Existing numbered sections below remain available to live scopes and
registers as maintained at the integrated baseline. Their PRD, methods,
proposals, order and audit belong to that undertaking. See [#47](https://github.com/sgttomas/chirality-engine/pull/47)
for its final acceptance.

## 1. Header and basis identity

### Workflow

| Field | Value |
|---|---|
| Workflow | `kind=workflow`, `source=bundled`, `sourceRootId=chirality-root`, `name=software-decomp` (pinned `workflows/index.json` entry) |
| Library | `sgttomas/chirality-library` commit `b5304652a084a574d69338180e8d8aaefe6e823c` (the `AGENTS.md` pin) |
| `DECOMP_ROOT` | `execution/_Decomposition/` |
| Checkpoint records | Git-native: the pull request carries each group's owner words and reviewed commit SHA. No `checkpoint_snapshots/` and no `_LATEST_*` pointers |

### Accepted basis

| Field | Value |
|---|---|
| Path | `docs/PRD.md` |
| Commit | `a21371738b89057f86410938a93537d362d46c77` (merge on `main`); the file there is byte-identical to the examined head `79fabf37d80933275f6730e9c5cdc79272fc2ed8` (blob `0fa8375eeb1382e096d121c779848d314c212858`) |
| Decision record | PR #46, `https://github.com/sgttomas/chirality-engine/pull/46`, §Checkpoint B |
| Owner's words (verbatim, PR #46) | "My only question or feedback would be that I'm not concerned about migration with breakage. There are no downstream users to worry about, so all the impacted project repos can be updated to whatever engine requires of them. Thoughts?" -> "yes everything else is good as written, so with that proposed edit being applied I don't need to review again. You may consider this the checkpoint approval. Make the update and proceed accordingly." |
| Accepted portions | `docs/PRD.md`, whole |
| Shared constraints | Target (`v0.5.0+`) requirements are accepted as direction, not as built. Breaking changes are allowed across engine revisions; no compatibility shims or deprecated forms are kept. The managed-harness shared folder layout (`IF-04`) stays compatible across revisions unless explicitly versioned. macOS on Apple silicon is primary, with clean platform seams for Windows and Linux. The non-goals in §7 are excluded |
| Conditions carried | `OQ-001`–`OQ-005` open at acceptance (see §1 Supporting inputs and §7) |

### Supporting inputs (not the accepted basis)

These refine how accepted requirements are met. Each Scope Item below cites
`docs/PRD.md` as its source; a supporting input appears only in `Notes`.
Structure signals from them create no Scope Item.

**S1. Owner's post-PRD directions (Engine Agent 0 session, 2026-12-04).**

- **S1.1 Managed versions, no special pin.** Codex, Claude Code and
  Antigravity are all managed installs the application offers for download,
  update and rollback. Each has a minimum compatible version and a latest
  tested version used by offline test fixtures; Codex test fixtures move to
  `0.174.0`.
- **S1.2 One stack for contained sessions.** The Codex-only protocol engine in
  `crates/embedded` is retired in `v0.5.0`. Contained sessions run on the
  four-layer stack, and `Anchor` accepts an optional host launch wrapper
  (such as `sandbox-exec`, a cleared environment, a process group) so a
  contained host keeps OS isolation beside digest-verified launch.
- **S1.3 Subagents and tools.** Subagents keep the application's domain MCP
  tools on every harness. For the engine's own `chirality` tools, a nested
  `assign` is refused where the harness identifies a subagent caller (Codex),
  and otherwise the call is routed to the parent thread.
- **S1.4 Dispositions accepted** ("Terrific. Well done. Proceed
  accordingly."):
  - `OQ-003`: the engine core keeps one small local routing index
    (`thread_id -> {harness, project_id, native_session_id, assigned_by,
    closed}`, no transcripts) and a small in-message sender/report mark on
    every harness; each adapter enforces, for its harness, that an assigned
    thread never starts above its assigner's access.
  - `OQ-004`: in-process Rust tools use the engine's stateless `mcp::Bridge`;
    optional application-supplied stateless HTTP MCP servers are wired
    directly to the selected harness with a fresh per-session auth header
    from an application callback. No engine HTTP proxy. No external servers
    in contained sessions.
  - `OQ-005`: adapters declare honest capability flags (`fork`, `steer`,
    settings). Where a harness does not declare mid-turn `steer`, `Send`
    during a running turn is queued and delivered at turn end.

**S2. Wire probes (2026-12-04; scratch profiles, loopback stub models,
unmodified `codex-cli 0.174.0`, `claude 2.1.337`, `agy 1.5.22`).**

- **Codex `0.174.0`.**
  - `config.mcp_servers.<name>` (`url` and `http_headers`) works on
    `thread/start`, on `thread/resume` in a fresh process, and on
    `thread/fork`. A `thread/resume` of an already-loaded thread keeps the
    live MCP connection until the thread is unloaded and reopened.
  - `approvalPolicy="on-request"` emits `mcpServer/elicitation/request`
    (answered `action: "accept"`). `approvalPolicy="never"` calls MCP with no
    prompt.
  - Subagents inherit `mcp_servers`, and Codex sends `_meta.threadId`.
  - With features disabled, every exec, patch, web, agent, goal and image tool
    is removed. Left are `request_user_input` and three read-only
    MCP-resource stubs (`list_mcp_resources`, `list_mcp_resource_templates`,
    `read_mcp_resource`), which `mcp::Bridge` refuses with `-32601`.
- **Claude Code `2.1.337`.**
  - Native subagents are visible on the wire as structured frames:
    `system/task_started`, `system/background_tasks_changed`,
    `parent_tool_use_id` on nested `assistant` frames, `system/task_updated`
    and `system/task_notification`.
  - `--restricted --tools "" --strict-mcp-config` offers only
    `mcp__domain__measure`, an exact match to the catalog.
- **Antigravity `1.5.22`.**
  - `invoke_subagent` is an opaque ACP tool call (`tool_call` `in_progress`,
    then `tool_call_update` `completed`), with no child session ID and no
    nested stream.
  - A restricted named agent (`tools: []` plus `mcpServers`) offers
    `call_mcp_tool`, `list_resources`, `read_resource` and `manage_task`, and
    no file, shell or web tool.

**S2a. Micro-checks after Group 1 (2026-12-04, same conditions).**

- **Codex `0.174.0`:**
  - No file under `CODEX_HOME` contains the MCP bearer or port.
  - Under `approvalPolicy="on-request"`, a per-tool
    `tools.<name>.approval_mode = "approve"` in `config.mcp_servers.<server>`
    runs the call with no elicitation. Server-level settings still prompt.
- **Claude Code `2.1.337`:** offers `--fork-session`.

**S2b. Live probes at Group 2 (2026-12-04, same conditions).**

- **Codex `0.174.0`:**
  - It still accepts `dynamicTools` (`G2-05`).
  - Two threads on one app-server each number their MCP JSON-RPC requests
    `0, 1, 2`.
- **Claude Code `2.1.337`:** `--allowedTools` naming an MCP tool runs the call
  with no prompt.
- **Antigravity `1.5.22`:** keeps an MCP server's registration, header
  included, in a `0o600` live-session database. It does not expand
  `${ENV_VAR}` there.
- **macOS:**
  - `/.vol/<dev>/<ino>` executes the verified inode.
  - `sandbox-exec`, with a deny-by-default `(allow process-exec (literal ...))`
    profile, matches the inode's canonical path and denies a decoy placed at
    the original pathname.

**S3. Contained-host seams observed in `sgttomas/SWBPIPE` at `a47e75ffc9`**
(public; observation only):

- **(a) Launch.** The host launches through `sandbox-exec` with a
  deny-by-default profile, a cleared environment, a process group and a fork
  observer.
- **(b) MCP inside the sandbox.** A second loopback port serves stateless
  HTTP MCP inside the deny-by-default sandbox, with the bearer passed on
  stdin.
- **(c) Provider relay.** A host loopback relay inspects the tool offers sent
  to the model.
- **(d) Frame prescan.** Before the engine parses a frame, the whole raw frame
  is scanned lexically: at most 128 KiB, valid UTF-8, no duplicate decoded
  JSON keys, no number tokens that lose precision.

**S4. Existing structure and completed pilot.**
`execution/PRODUCT_STRUCTURE.md` at `a213717` is provisional. It holds
`MOD-01`–`MOD-06`, `IF-01`–`IF-12` and the completed `PKG-01`
(`DEL-01-01`–`DEL-01-03`, `SOW-001`–`SOW-008`, `OBJ-001`–`OBJ-003`).

### Stable ID continuation

`PKG-01`, `DEL-01-01`–`DEL-01-03`, `SOW-001`–`SOW-008`, `OBJ-001`–`OBJ-003`,
`MOD-01`–`MOD-06` and `IF-01`–`IF-12` keep their meaning. This decomposition
numbers new Scope Items from `SOW-009` and new Objectives from `OBJ-004`.
New Packages, Deliverables, Modules and Interfaces are proposed at Group 2.

## 2. Vocabulary Map

| CanonicalTerm | Synonyms | Notes |
|---|---|---|
| Harness | supplier runtime, agent runtime, CLI | The supplier's unmodified program: Codex app-server, Claude Code `claude`, Antigravity `agy acp`. Another project owns it (`MOD-06`) |
| Adapter | harness adapter, native adapter | Engine code that speaks one harness's wire beneath the core. In `v0.4.0` Codex is not an adapter: it is the core |
| Engine Core | harness-agnostic core, core | Owns projects, threads, turns, the numbered event stream, workflows and the person's part (`REQ-010`). Not the Codex session of `v0.4.0` |
| Desktop Kit | optional parts | The Tauri adapter (`crates/tauri`) and `@chirality/engine-ui` (`packages/ui`). Optional; the Engine Core does not depend on them |
| Managed Install | managed harness | A harness installed by the person into the shared folder (`IF-04`): Install, Ready, Update, Cancel, Roll back, and Apply for Codex |
| `path_override` | named executable | Rust-only: a host names a harness executable. Not managed, and not offered in the standard interface (`REQ-006`) |
| Minimum Version | floor, minimum compatible version | The oldest release a Managed Install accepts |
| Tested Version | reference version, latest tested version | The release offline test fixtures and recorded transcripts are taken at. Replaces "the Codex pin" as a user-facing idea (S1.1) |
| Pin | Codex pin, `CODEX_MINIMUM` | `v0.4.0` term: the single Codex revision the engine treats as special. Retiring as a user-facing idea; see §7 `G1-02` |
| `Anchor` | digest-anchored launch, `probe` | Opens an executable once, checks its digest and runs exactly the file it hashed (`IF-01`, `REQ-004`) |
| Host Launch Wrapper | launch wrapper | An optional host-supplied wrapper (for example `sandbox-exec`, cleared environment, process group) applied to an `Anchor` launch (S1.2) |
| Stateless Streamable HTTP MCP | MCP tool plane, stateless MCP | The one tool contract: `POST /mcp`, JSON responses, no SSE, no stdio child processes (`REQ-007`) |
| `mcp::Bridge` | bridge | The engine's loopback endpoint serving in-process Rust tools under a `TurnLease` (`IF-10`). One server of the contract, not the contract |
| External MCP Server | application-supplied MCP server | An application's own stateless HTTP MCP server, wired directly to the harness; the application owns its auth |
| Tool Namespace | namespace | A named tool set in a session; `0..N` per session; `chirality` is reserved (`REQ-009`) |
| `TurnLease` | admission lease | Admits tool calls only while a turn runs; withdrawn on Stop, completion and shutdown (`REQ-008`) |
| Dynamic Tools | Codex `dynamicTools` | Codex-only `v0.4.0` way of giving tools on `thread/start`; replaced by the MCP contract (`REQ-007`) |
| Standard Session | desktop session | A session on a person's desktop with the harness's own approvals and tools |
| Contained Session | strict session, embedded session | A session under a host's catalog-only policy, bounded memory and one `TerminationCause` (`REQ-017`). A mode of every adapter in the target; a separate Codex engine (`crates/embedded`) in `v0.4.0` |
| Contained Host | strict host | An application that owns launch, admission, OS sandboxing and domain authorization (§2), for example `SWBPIPE` |
| Thread Assignment | assignment, `chirality` tools | One engine thread assigning work to another engine thread, possibly on another harness (`REQ-015`, `IF-06`) |
| Native Subagent | subagent | A child agent the harness itself starts inside one thread. Not an engine thread; shown under its parent where the supplier exposes it (`REQ-016`) |
| Routing Index | assignment index | The engine's small local record of which thread runs where and who assigned it; never transcripts (S1.4 `OQ-003`) |
| Capability Flag | declared capability | What an adapter declares its harness offers (`fork`, `steer`, settings); the interface offers actions by it (`REQ-011`) |
| Harness Ports | adapter trait, `HarnessAdapter`, `HarnessInstalls` | The core's in-process contract to adapters and managed installs (`IF-13`, Group 2). The core reaches harnesses only through it |
| Coupled core | — | Deliverables whose shared interfaces are decided together and examined by one shared check (contract glossary) |
| Queued Send | queued delivery | `Send` during a running turn on a harness without `steer`, delivered at turn end (S1.4 `OQ-005`) |
| Baseline / Target | built / direction | PRD standing: Baseline is built in `v0.4.0`; Target is `v0.5.0+` direction, not evidence |

## 3. Structured Scope of Work (SSOW)

Provenance: `SOW-001`–`SOW-008` and `OBJ-001`–`OBJ-003` belong to the
completed `PKG-01` verification gate, held in `execution/PRODUCT_STRUCTURE.md`
§3. They are not restated here. `v0.5.0` scope begins at `SOW-009`.

`SourceRef` cites `docs/PRD.md` at `a213717`. `Sx` in Notes cites a supporting
input in §1.

### Engine Core and API

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-009 | IN | A harness-agnostic core owns projects, threads, turns, the numbered event stream, workflows and the person's part; Codex, Claude Code and Antigravity are adapters beneath it and none is privileged in the core | REQ-010; §3 layers 3–4; Goal 4 | Inverts the `v0.4.0` shape where Codex is the core |
| SOW-010 | IN | The engine keeps one typed Rust API with no dependency on an application or UI framework, and the interface's TypeScript types stay generated from it | REQ-001; Goal 3 | Baseline kept through the restructure |
| SOW-011 | IN | A thread's harness, models and settings are chosen at creation and survive a change of default and a restart; each harness starts independently, so an absent executable, sign-in need or start failure affects only that harness | REQ-002 | Baseline kept under the new core |
| SOW-012 | IN | Every event is numbered and every snapshot and thread read carries its last number, so a gap is detected and repaired by reading again, on every adapter | REQ-014 | Baseline kept |
| SOW-013 | IN | The engine writes no durable copy of transcripts; history is loaded from the supplier when a thread opens and the live conversation is held in memory | REQ-014; §7 | Baseline kept on all three adapters |
| SOW-014 | IN | Workflows are discovered in the folders the application names each time they are asked for, shown with name, summary and source, and picked into a message on every harness | REQ-013; Goal 2 | Baseline kept |
| SOW-015 | IN | Approvals and questions are the harness's own, passed straight to the person and answered through the API, on every harness | REQ-012 | Baseline kept |
| SOW-016 | IN | Each adapter declares its harness's capabilities (at least `fork`, mid-turn `steer` and supplier settings), and the interface offers each action by the selected harness's declaration; no capability or event is faked | REQ-011; Goal 4 | S1.4 `OQ-005` |
| SOW-017 | IN | Where a harness does not declare mid-turn `steer`, a message sent during a running turn is queued and delivered when the turn ends | REQ-011 (Target fallback policy); §9 `OQ-005` | S1.4 `OQ-005`. See `G1-03` |

### Managed harnesses and verified launch

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-018 | IN | Each harness is a Managed Install in the shared folder with Install, Ready, Update, Cancel and Roll back (and Apply for Codex's pending restart), running work undisturbed, nothing bundled, nothing found on `PATH`, nothing downloaded unasked, and a failed or cancelled update leaving the working version | REQ-003; §3 layer 1 | Baseline kept |
| SOW-019 | IN | Releases are the supplier's unmodified official ones, checked against the published checksum and a version probe | REQ-003 | Baseline kept |
| SOW-020 | IN | Each harness has a Minimum Version and a Tested Version, and no harness is presented to the person as a special pinned install | REQ-003; Goal 4; §8 Supplier protocols | S1.1. See `G1-02`, `G1-06` |
| SOW-021 | IN | The managed-harness shared folder layout stays compatible across engine revisions unless a change is explicitly versioned | §6 Shared folder | `IF-04`, frozen |
| SOW-022 | IN | Every harness launch goes through `Anchor`: nothing runs before its digest is checked, the file hashed is the file run, and where a platform cannot establish that, the launch fails with a typed error | REQ-004 | Baseline kept |
| SOW-023 | IN | A host can give `Anchor` a Host Launch Wrapper (for example `sandbox-exec`, a cleared environment, a process group) so a contained host keeps OS isolation beside digest-verified launch | REQ-017; §2 Contained hosts ("own process launch … OS sandboxing"); REQ-004 | S1.2; S3(a) |
| SOW-024 | IN | Supplier authentication and profiles belong to the supplier runtime; the engine never enters, reads or stores a credential | REQ-005 | Baseline kept |
| SOW-025 | IN | In Rust only, a host may name a harness executable (`path_override`); it is not managed and the standard interface has no such mode | REQ-006 | Baseline kept |
| SOW-026 | IN | Each supplier starts in its own process group, and when the engine stops it or it dies, the group is ended while the supplier is still unreaped, where the OS allows | REQ-021 | Target |

### MCP tool plane

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-027 | IN | An application's tools reach Codex through the same Stateless Streamable HTTP MCP contract as Claude Code and Antigravity, and Codex dynamic tools are retired | REQ-007; §3 layer 2; §9 `OQ-001` | S2 Codex. See `G1-01` |
| SOW-028 | IN | The MCP endpoint's conditions hold on every harness: loopback only; a bearer private to one supplier process or session, compared in constant time, registered only with that supplier and kept out of formatting, logs and engine persistence; discovery before the first prompt; calls admitted only under an active `TurnLease`; authority withdrawn on Stop, completion and shutdown; bounded payloads, concurrency and time; reused request IDs refused; raw arguments readable by the host | REQ-008 | Baseline on Claude Code and Antigravity; extends to Codex with SOW-027 |
| SOW-029 | IN | A session carries `0..N` Tool Namespaces over the one contract (application namespaces, External MCP Servers, the engine's `chirality` namespace), and an application cannot take a reserved namespace | REQ-009 | Target; reserved-namespace check is Baseline |
| SOW-030 | IN | External MCP Servers are wired directly to the selected harness for standard sessions only: an authenticated server gets a fresh per-session auth header from an application callback on a harness that declares `external_mcp_auth: true`; an unauthenticated server is accepted; on a harness that declares `external_mcp_auth: false` (Antigravity `1.5.22`) an authenticated server gets a typed refusal before the callback is invoked | REQ-009; REQ-018; §9 `OQ-004` | S1.4 `OQ-004`. Qualified by owner decision 3 (`D-16`) and the Group 3 Round 1 repair (`D-19`) |
| SOW-031 | IN | Every admitted tool call reaches its handler with the calling thread, turn and project on every harness, and the application keeps custody of admitted work if the caller goes away | REQ-018 | Target: project always set, including on Codex |
| SOW-032 | IN | Native Subagents keep the application's domain tools on every harness | REQ-007; REQ-018; Goal 4 | S1.3; S2 Codex inheritance |
| SOW-066 | IN | A bearer a supplier persists grants no authority beyond its session (the engine's loopback bridge is revoked on close); a bearer whose lifetime the engine does not control is never handed to a supplier that persists it | REQ-008; REQ-005 | IN at Group 2 (`D-02`). Rewritten by owner decision 3 (`D-16`). Codex `0.174.0` and Claude Code `2.1.337` write no bearer to disk. Antigravity `1.5.22` keeps it in a `0o600` live-session database (S2b) |
| SOW-067 | IN | An application decides, per tool, whether a call needs the person's approval, and each adapter expresses that through the harness's own approval setting; where a harness has none, a capability flag says so, and the engine never answers a prompt | REQ-012; REQ-018 | `TBD` at Group 1. Set IN by owner decision 4 (`D-16`). Codex `0.174.0` `tools.<name>.approval_mode`; Claude Code `2.1.337` `--allowedTools` (S2a, S2b) |

### Assignment and subagents

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-033 | IN | One thread can assign work to another, message it, list and read threads, and close the assignment, whichever harnesses the two threads run | REQ-015; §5 scenario 4 | Target across harnesses |
| SOW-034 | IN | An assigned thread never starts above its assigner's access level on any harness, and reaches a higher level only through the harness's own permission request | REQ-015 | S1.4 `OQ-003`: enforced by each adapter |
| SOW-035 | IN | The engine keeps only the routing metadata assignment needs (harness, project, native session ID, assigner, closed), with no transcripts, plus an in-message sender/report mark, on every harness | REQ-015; §7 (no second store); §9 `OQ-003` | S1.4 `OQ-003` |
| SOW-036 | IN | A nested `assign` from a Native Subagent is refused where the harness identifies the subagent caller, and otherwise the call is attributed to the parent thread | REQ-015; REQ-016 | S1.3; S2 Codex `_meta.threadId` |
| SOW-037 | IN | Where a supplier exposes subagents, each is shown under the thread that started it, read and followed live, and stoppable, showing only what the supplier exposes | REQ-016; REQ-011; §9 `OQ-002` | S2: structured on Claude Code; opaque tool call on Antigravity. See `G1-01` |

### Contained sessions

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-038 | IN | A contained host can run a session on any harness over its own launch and transport, with digest-verified launch, a strict catalog-only policy that ends the session on anything outside the catalog, memory reserved up front and never grown, typed refusals and item classes, and one terminal cause with fixed precedence readable after close | REQ-017; §5 scenario 3; §3 layer 3 | Target on all three. See `G1-07` |
| SOW-039 | IN | Contained sessions share the engine's types, harness ports, launch, tool plane and adapters, and bypass the desktop store, snapshot, numbered events and `chirality` namespace; the separate Codex-only contained engine is removed | REQ-017; §3 layer 3; §6 Breaking changes | S1.2. Restated at Group 2 (owner decision 2, `D-16`). Removes `IF-02` in its present form |

### Desktop Kit

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-040 | IN | The Tauri adapter carries one `engine:<method>` command per IPC-callable engine operation, and every event with its mark | REQ-019 | Baseline kept as operations change |
| SOW-041 | IN | The interface package's parts (`EngineClient`, store hooks, `ItemView`, approvals and questions, the `Harnesses` manager) work inside an application's own layout, `StandardLayout` composes them, and the parts use nothing the engine does not expose | REQ-019; §2 Standalone domain applications; §5 scenario 2 | Baseline kept |
| SOW-042 | IN | From inside an application, a person with no harness installs one with progress and Cancel, signs in through that supplier, adds a project, updates and rolls back without disturbing running turns, applies Codex's pending restart when nothing runs, and finds every thread where it was after quitting | §5 scenario 1; REQ-003 | Must hold on each harness |
| SOW-043 | IN | A person can fork a thread at a message where the harness declares `fork`, and review the agent's changes as diffs | §5 scenario 4; REQ-011 | Baseline on Codex; other harnesses by capability (SOW-016) |

### Test fidelity

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-044 | IN | For each harness, engine tests run that supplier's real runtime against a local stub model with scratch profiles, and the interface's tests replay data the engine produced from those runs | REQ-020; §5 scenario 5; Goal 5 | Target for target capabilities |
| SOW-045 | IN | Each harness has recorded test data taken at its Tested Version, and moving a Tested Version re-records that data (Codex to `0.174.0`, with protocol types regenerated) | REQ-020 (formal reference-version qualification); §8 Supplier protocols | S1.1 |

### Code quality and platform

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-046 | IN | Engine and interface modules stay under about 600 lines and each does one job | Goal 5; §7 | Condition on all `v0.5.0` code |
| SOW-047 | IN | The set of IPC-callable engine operations is declared once, and the Tauri commands, their permission set and the interface client cannot disagree with it | REQ-019; REQ-001; Goal 5; §7 (hand-shaped data) | Grounded in Goal 5 generally. See `G1-05` |
| SOW-048 | IN | Boundaries between engine parts are held by the compiler or build graph (crate or visibility boundaries) wherever they can be | Goal 5 (typed boundaries); §7 (one module doing several jobs) | Grounded in Goal 5 generally. See `G1-05` |
| SOW-049 | IN | Platform seams (`Anchor`, process lifecycle, paths) stay clean so Windows and Linux can follow without redesign, with macOS on Apple silicon primary | §6 Platform | — |

### Excluded

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-050 | OUT | Windows and Linux as built and qualified targets in `v0.5.0` | §6 Platform | Seams only (SOW-049) |
| SOW-051 | OUT | Any application's own domain, interface, authorization or release | §1 Out of scope | — |
| SOW-052 | OUT | Compatibility shims or deprecated forms kept across engine revisions | §6 Breaking changes | `IF-04` excepted (SOW-021) |
| SOW-053 | OUT | An engine HTTP proxy in front of External MCP Servers | §9 `OQ-004` | S1.4 `OQ-004` |
| SOW-054 | OUT | Explanatory text, warnings and disclosures the person did not ask for | §7 | — |
| SOW-055 | OUT | A records store, ledger, or second store of conversations a harness already keeps | §7 | — |
| SOW-056 | OUT | A permission or trust model of the engine's own on top of a harness's | §7 | — |
| SOW-057 | OUT | State words and counters the person has to interpret | §7 | — |
| SOW-058 | OUT | Requirements, tests or reviews about the wording of the interface | §7 | — |
| SOW-059 | OUT | Hand-shaped data between engine and interface | §7 | Held positively by SOW-010 |
| SOW-060 | OUT | Stages, staleness tracking, or a declared workflow position in the engine | §7 | — |
| SOW-061 | OUT | A standalone daemon, CLI or network-service mode of the engine | §7 | — |
| SOW-062 | OUT | Applications hosted inside another application | §7 | — |

### Unresolved

| ScopeItemID | InOutStatus | ScopeItemStatement | SourceRef | Notes |
|---|---|---|---|---|
| SOW-063 | TBD | Whether the engine scans each whole raw frame lexically (size, UTF-8, duplicate keys, precision-losing numbers) before parsing it in contained sessions, or the host keeps that check | REQ-017; §2 Contained hosts | S3(d). The PRD is silent; awaits the contained host's own choices |
| SOW-064 | TBD | Whether contained sessions support a tool endpoint reachable inside a host's deny-by-default sandbox with the bearer passed by the host (for example on stdin), or the host keeps that | REQ-017; REQ-008; §2 Contained hosts | S3(b) |
| SOW-065 | TBD | Whether the engine has any part in inspecting the tool offers a harness sends to its model, or that stays with the host | REQ-017; §2 Contained hosts | S3(c) |

## 4. Objectives

| ObjectiveID | Statement | Success condition | Source | Scope Items (best effort) |
|---|---|---|---|---|
| OBJ-004 | Harnesses are equal | The same engine scenarios pass on each adapter. All harnesses use the same operations; the core depends on no adapter and has no harness-specific behaviour (retaining the public Harness enum and Harness::ALL). Differences are only where a capability flag says the supplier lacks it | Goal 4; REQ-010; REQ-011 | SOW-009, SOW-011–SOW-017, SOW-037 |
| OBJ-005 | First use and harness lifecycle work | §5 scenario 1 holds for each of the three harnesses, from no harness installed to update, roll back, Apply and restart | §5.1; REQ-003; REQ-004 | SOW-018–SOW-022, SOW-024–SOW-026, SOW-042 |
| OBJ-006 | A standalone domain application's tools work on every harness | §5 scenario 2 holds: tools are discovered and called on a thread of each installed harness, admitted only during a running turn and refused after Stop, with thread, turn and project on every call | §5.2; REQ-007–REQ-009; REQ-018 | SOW-027–SOW-032, SOW-041, SOW-066, SOW-067 |
| OBJ-007 | Contained sessions work on every harness on one stack | §5 scenario 3 holds on each harness, on the unified stack, with no separate contained engine left | §5.3; REQ-017 | SOW-023, SOW-038, SOW-039 |
| OBJ-008 | Workflow and assignment work across harnesses | §5 scenario 4 holds: a workflow is picked, approvals are answered, diffs are reviewed, forks follow capability, and a thread on one harness assigns, messages, reads and receives a report from a thread on another | §5.4; Goal 2; REQ-013; REQ-015; REQ-016 | SOW-014–SOW-017, SOW-033–SOW-037, SOW-043 |
| OBJ-009 | Tests reflect what each harness really sends | §5 scenario 5 holds for each harness at its Tested Version | §5.5; REQ-020; Goal 5 | SOW-044, SOW-045 |
| OBJ-010 | The engine is embeddable and the code is exemplary | One typed API with generated bindings and a passing consumer check. Modules within size. Boundaries held by compiler or check. One declaration per IPC operation | Goals 3, 5; REQ-001; REQ-019; §6; §7 | SOW-010, SOW-040, SOW-046–SOW-049 |

Each `IN` Scope Item maps to at least one Objective. Each Objective maps to
Scope Items.

## 5. Work-domain signals (source-grounded, pre-Package)

These are cohesive areas of work implied by the scope. They are not
Packages.

- **Core inversion.** Moving projects, threads, turns, events, workflows and
  the person's part out of the Codex session into a harness-agnostic core
  (SOW-009–SOW-017).
- **Managed harnesses and launch.** Version floors and Tested Versions for
  three equal Managed Installs, `Anchor` with a Host Launch Wrapper, and
  process-group lifecycle (SOW-018–SOW-026).
- **Tool plane.** Moving Codex from dynamic tools to stateless MCP, `0..N`
  namespaces, External MCP Servers, and the project on every call
  (SOW-027–SOW-032).
- **Orchestration.** Cross-harness assignment, the Routing Index, the access
  ceiling per adapter, and subagent visibility and nesting (SOW-033–SOW-037).
- **Containment.** Contained mode in each adapter and retirement of the
  separate Codex contained engine (SOW-038, SOW-039; TBD SOW-063–SOW-065).
- **Desktop Kit.** IPC commands and the interface parts following the new
  API, first use and lifecycle in the interface, and one declaration of IPC
  operations (SOW-040–SOW-043, SOW-047).
- **Test fidelity.** Per-harness real-runtime tests, recorded data at Tested
  Versions, and Codex `0.174.0` (SOW-044, SOW-045).
- **Structure and gate.** Module size, compiler-held boundaries and platform
  seams (SOW-046, SOW-048, SOW-049).

## 6. Product structure signals (source-grounded, pre-design)

These are signals only. Modules, Interfaces and Allocation are proposed at
Group 2.

### Runtimes and processes

- Rust library `crates/engine` in the application's host process (PRD §1).
- Rust library `crates/embedded` today: `Anchor` and the Codex contained
  engine (`IF-01`, `IF-02`).
- Tauri desktop host, `crates/tauri` (PRD §1; `IF-07`).
- TypeScript/React webview, `packages/ui` (PRD §1; `IF-08`).
- One supplier child process per harness, or per session for Claude Code and
  Antigravity (PRD §3 layer 1; `IF-09`, `IF-11`, `IF-12`).
- A loopback HTTP MCP listener per supplier process or session (`IF-10`;
  REQ-008).
- For an External MCP Server, the application's own process (REQ-009).

### Trust and containment boundaries

- **Launch.** The digest-anchored `Anchor` (REQ-004). Containment from the host
  around launch (S1.2, S3(a)).
- **Tool admission.**
  - Loopback only, with a per-process or per-session bearer compared in
    constant time.
  - `TurnLease` admission.
  - The host may read raw arguments: `start_raw` (REQ-008; `IF-10`).
  - In contained sessions, a whole-frame prescan before parsing (S3(d);
    TBD SOW-063).
- **Credentials.** Credentials and profiles are owned by the supplier
  (REQ-005).
- **Access ceiling.** The assigner's access is the ceiling for an assigned
  thread (REQ-015; `IF-06`).
- **Catalog.** Contained sessions are limited to the catalog (REQ-017).
- **The PRD is silent** on how a strict catalog-only policy treats the tools
  each supplier keeps after restriction (S2; `G1-07`).

### Public contracts and stored formats

- **Defined interfaces.** `IF-01`–`IF-12` in `execution/PRODUCT_STRUCTURE.md`
  §2.
- **Frozen shared folder.** `IF-04` (shared folder) is frozen (PRD §6).
- **IPC commands.** `IF-07` names one set in four places:
  `crates/tauri/src/commands.rs`, `COMMANDS` (28) in
  `crates/tauri/src/lib.rs`, `crates/tauri/permissions/engine.toml` and
  `packages/ui/src/engine/commands.ts`.
- **Package exports.** `IF-08` is the export set of `@chirality/engine-ui`.
- **MCP bridge.** `IF-10` is `mcp::Bridge`.
- **Retiring interfaces.**
  - `IF-02` (`EmbeddedEngine` and related) is the contract SOW-039 retires.
  - `IF-09` is defined as `external:codex-0.171.0`; SOW-045 moves it.
  - `IF-05` (`EngineHooks`) is the extension point that SOW-009 and SOW-033
    reshape.
- **Engine stored state.** The PRD names no new stored format.
  - `harness-threads.json` (native adapters' thread index,
    `crates/engine/src/harness/index.rs`) is engine state. It already holds
    routing data (harness, native ID, project, settings) and no history.
  - The Routing Index (SOW-035) is new engine state.
  - Whether either is a published layout is a Group 2 question.

### Stated architecture and dependency direction

PRD §3 states four layers:

1. managed harnesses and verified launch;
2. the stateless MCP tool plane;
3. symmetric adapters, standard and contained;
4. the harness-agnostic core and the optional Desktop Kit.

The core must not privilege a harness (REQ-010). The engine depends on no
application or UI framework (REQ-001). The Desktop Kit is optional (§1). The
PRD does not state a full order among layers 2–4; Group 2 proposes it.

### Parts another project owns

`MOD-06`: Codex app-server, Claude Code `claude` and Antigravity `agy acp`,
each at its Tested Version (`IF-09`, `IF-11`, `IF-12`). The engine changes
none of them.

### Observed structure of `v0.4.0` (at `a213717`)

Sources: `execution/PRODUCT_STRUCTURE.md` and sampled code.

- **Present parts.**
  - `MOD-06` is external.
  - `MOD-01` is `crates/embedded`: `Anchor` plus the Codex contained engine.
  - `MOD-02` is `crates/engine`: the Codex core, native adapters, `mcp`,
    managed installs and the API.
  - `MOD-03` is `crates/engine/src/assignment`.
  - `MOD-04` is `crates/tauri`.
  - `MOD-05` is `packages/ui`.
  - Order: `MOD-06 -> MOD-01 -> MOD-02 -> MOD-03 -> MOD-04 -> MOD-05`.
- **Dependency against the order.** `crates/engine/src/lib.rs` constructs
  `assignment::Assignments` (`MOD-02 -> MOD-03`). This is a recorded
  departure. It is held by `layering_tests` and by a JavaScript
  core-layering scan in `.github/scripts/safety-scan.mjs`, not by the
  compiler. (`DEL-02-04` retired that scan once `crates/core` became a
  separate crate depending on no other workspace crate.)
- **Collisions and duplicated declarations.**
  - **`IF-07` command lists.** The 28-command list is kept by hand in four
    files across `MOD-04` and `MOD-05`.
  - **`MOD-02` contents.** `MOD-02` combines several things that could change
    independently: the Codex session, the native adapters, the MCP bridge
    and managed installs. Its depth note in `PRODUCT_STRUCTURE.md` §3 says
    so.
  - **`MOD-01` contents.**
    - `MOD-01` mixes `Anchor`, which every launch uses, with a Codex-only
      contained state machine.
    - `crates/engine` uses only `embedded::probe` (`Anchor`, `Pipe`,
      `SpawnSpec`) from it, plus a re-export.
- **Responsibilities implemented twice.**
  - **Application tools.** Codex `dynamicTools` (`crates/engine/src/protocol.rs`,
    `tools.rs`) and `mcp::Bridge` (Claude Code, Antigravity) both carry
    application tools.
  - **Codex wire handling.** There is a Codex wire client in `crates/engine`
    and a separate Codex wire state machine in `crates/embedded/src/wire.rs`.
  - **Thread listing.** Native threads are listed from
    `harness-threads.json`, but Codex threads are listed with
    `thread/list` (`crates/engine/src/threads.rs`).
- **A boundary policed only by a custom parser.** Module ownership and
  layering are checked by JavaScript source scanners: `boundary-check.mjs`,
  `safety-scan.mjs`, `product-structure.mjs` and `rust-modules.mjs`.
  Together `.github/` holds about 6,900 lines.
  - The `MOD-03` boundary inside the `crates/engine` crate cannot be held by
    the build graph today. Group 2 judges whether a crate or visibility
    boundary should replace the scan (`product-structure.md` §Depth, "A
    boundary policed only by a custom parser").
- **Test data.** Recorded transcripts exist only for Codex
  (`crates/engine/fixtures/codex`, `crates/embedded/fixtures/codex`). Claude
  Code and Antigravity are exercised live against loopback models
  (REQ-020).
- **Stewards.** No Package stewards `MOD-01`–`MOD-06` yet
  (`PRODUCT_STRUCTURE.md` §1 Open issues). Stewards are assigned at Group 2
  from scope-derived Packages, not from crates.

## 7. Packages

Packages are drawn from the work domains in §5. `PKG-01` keeps its
accepted domain and takes the two gate items that `v0.5.0` adds.

| PackageID | Name | ScopeDescription | Inclusion | Exclusion |
|---|---|---|---|---|
| PKG-01 | Verification Gate & Boundary Enforcement | The checks that hold the product's boundaries on every pull request | Gate steps, boundary and size checks, gate attacks | Product code; live supplier tests (SOW-008) |
| PKG-02 | Engine Core & Orchestration | The harness-agnostic core and what it decides, and the desktop assembly that wires it: projects, threads, turns, events, workflows, the person's part, capabilities, routing and assignment | Core API and rules; routing index; turn-delivery queue; cross-harness assignment; desktop assembly | Supplier wire; installs; tool transport |
| PKG-03 | Harness Supply & Verified Launch | Getting a harness onto the machine and launching it: managed installs, versions, `Anchor`, launcher seam, supervisor, launch wrapper, platform seams | Shared folder, release checks, launch, process lifecycle | What happens after launch |
| PKG-04 | Harness Adapters & Test Fidelity | Speaking each supplier's wire as an equal adapter, and proving it against the real runtime | Codex, Claude Code and Antigravity adapters; tested versions; conformance suite and replay; per-harness access ceiling and subagents | Contained mode (PKG-06); tool transport (PKG-05) |
| PKG-05 | MCP Tool Plane | Carrying tools to every harness over stateless Streamable HTTP MCP | The bridge, leases, namespaces, Codex on MCP, per-tool approval, external servers, bearer handling | Tool semantics, which belong to the application |
| PKG-06 | Contained Sessions | Running a strict session for a contained host on any harness | The contained contract, contained mode per adapter, retirement of the Codex-only engine | The host's own sandbox, relay and admission |
| PKG-07 | Desktop Kit | The optional Tauri adapter and interface package | IPC commands, interface parts, `StandardLayout`, the IPC thin path | Any application's own layout or domain |

## 8. Deliverables

`Deliverables.csv` holds every field. The phase hints give the stated order.
§13 gives the treatments.

| DeliverableID | Name | Type | Envelope | PhaseHint |
|---|---|---|---|---|
| DEL-01-01 | Native Module/Dependency Boundary Check & Mechanical PR Diff Router | CI_CD_CHANGE | M | 0 (completed) |
| DEL-01-02 | Fast Purpose-Bound PR Gate, Coverage/Mutation & Failing-Main Disarm | CI_CD_CHANGE | M | 0 (completed) |
| DEL-01-03 | Adversarial Gate-Attack Regression Suite | TEST_SUITE | M | 0 (completed) |
| DEL-01-04 | Native Boundary and Module-Size Checks | CI_CD_CHANGE | M | 6 |
| DEL-02-01 | Harness-Agnostic Core and Harness Ports | EXTENSION_POINT | L | 2 (coupled core) |
| DEL-02-02 | Unified Routing Index | DATA_MODEL_CHANGE | M | 2 |
| DEL-02-03 | Capability Flags and Shared Turn-Delivery Queue | BACKEND_FEATURE_SLICE | M | 2 |
| DEL-02-04 | Cross-Harness Assignment in the Core | CAPABILITY_SLICE | L | 4 |
| DEL-02-05 | Harness-Neutral Public API | API_CONTRACT | M | 2 |
| DEL-03-01 | Minimum and Tested Versions | BACKEND_FEATURE_SLICE | S | 2 |
| DEL-03-02 | Managed Installs Module | BACKEND_FEATURE_SLICE | M | 2 |
| DEL-03-03 | Anchor Crate, Launcher Seam and Process-Group Supervisor | SECURITY_CONTROL | M | 1 |
| DEL-03-04 | Host Launch Wrapper | SECURITY_CONTROL | S | 5 |
| DEL-04-01 | Codex Tested Version 0.174.0 | TEST_SUITE | M | 1 |
| DEL-04-02 | Shared Adapter Conformance Suite and Replay | TEST_SUITE | M | 1 |
| DEL-04-03 | Codex Adapter on the Harness Ports | BACKEND_FEATURE_SLICE | L | 2 (coupled core) |
| DEL-04-04 | Access Ceiling per Adapter | SECURITY_CONTROL | M | 4 |
| DEL-04-05 | Subagent Visibility and Fork on Claude Code and Antigravity | BACKEND_FEATURE_SLICE | M | 4 |
| DEL-05-01 | Tool Plane Module and Per-Caller Leases | BACKEND_FEATURE_SLICE | M | 3 |
| DEL-05-02 | Codex on the Tool Plane | CAPABILITY_SLICE | M | 3 |
| DEL-05-03 | External MCP Servers | CAPABILITY_SLICE | M | 3 |
| DEL-06-01 | Contained Mode Contract and Codex Contained Mode | CAPABILITY_SLICE | L | 5 |
| DEL-06-02 | Contained Mode on Claude Code and Antigravity | CAPABILITY_SLICE | M | 5 |
| DEL-07-01 | One Declaration of IPC Operations and IPC Thin Path | API_CONTRACT | M | 6 |
| DEL-07-02 | Harness Lifecycle in the Interface | UX_UI_SLICE | M | 6 |
| DEL-07-03 | Conversation Parts by Capability | UX_UI_SLICE | M | 6 |

**Stated order.**

1. `DEL-04-01`, `DEL-03-03`, `DEL-04-02`.
2. The pre-cut gate change (§13). Then the coupled core {`DEL-02-01`,
   `DEL-04-03`}, `DEL-02-02`, `DEL-03-02`, `DEL-03-01`, `DEL-02-03` and
   `DEL-02-05`.
3. `DEL-05-01`, `DEL-05-02`, `DEL-05-03`.
4. `DEL-04-04`, `DEL-02-04`, `DEL-04-05`.
5. `DEL-03-04`, `DEL-06-01`, `DEL-06-02`.
6. `DEL-07-01`, `DEL-07-02`, `DEL-07-03`, `DEL-01-04`.

**What is removed.**

| Deliverable | Removes |
|---|---|
| `DEL-04-03` | Codex code and the Codex `Store` from the core |
| `DEL-02-02` | `harness-threads.json` and the Codex-only thread routing |
| `DEL-03-02` | Install code from the assembly crate |
| `DEL-02-05` | Codex-specific names in IF-03 |
| `DEL-05-02` | Codex `dynamicTools` for standard-session application tools |
| `DEL-02-04` | `MOD-03`, `IF-05`, the temporary `pub` core store module, and `dynamicTools` for the `chirality` namespace |
| `DEL-06-01` | `crates/embedded`'s Codex engine and `IF-02`, the last use of `dynamicTools` |
| `DEL-07-01` | Three hand-kept command lists |
| `DEL-01-04` | The JavaScript module parsers (the core-layering scan was retired in `DEL-02-04`) |

## 9. Scope Ledger

`ScopeLedger.csv` is authoritative. It holds all 67 Scope Items:
`SOW-001`–`SOW-008` of the completed `PKG-01`, and `SOW-009`–`SOW-067`.

- Every item has exactly one `PackageID`.
- Every `IN` item maps to at least one Deliverable.
- `OUT` and `TBD` items map to none.

## 10. Coverage & Telemetry

Revision: Group 2, revision 4 (the owner's Group 2 decisions applied to
`610c3a6`, then the Group 3 audit Round 1 repair of `5d2b8e2`), 2026-12-04, on
accepted Group 1 commit `edc0abc`.

| Metric | Value |
|---|---|
| ScopeItemCount | 67 (IN 50, OUT 14, TBD 3) |
| PackageCount | 7 |
| DeliverableCount | 26 (23 new; 3 completed in `PKG-01`) |
| ObjectiveCount | 10 (`OBJ-001`–`OBJ-010`) |
| UnassignedScopeItems | 0 |
| ScopeItemsWithoutDeliverableMapping (IN) | 0 |
| UnmappedObjectives | none |
| ContextEnvelopeCounts | S 2, M 20, L 4, XL 0 |
| ModuleCount / InterfaceCount | 10 (`MOD-01`–`MOD-10`, one retiring) / 17 (`IF-01`–`IF-17`, two retiring) |
| ModulesWithoutSteward | none |
| InterfacesWithoutOneDefiner | none |
| ContendedModulesWithoutTreatment | none |
| Register validator | `validate_decomposition_registers.py execution --families XRG`: 0 errors, 0 warnings |

**Contended Modules.**

| Module | Deliverables that land in it | Deliverables | Packages | Treatment |
|---|---|---|---|---|
| `MOD-01` | DEL-03-03, DEL-03-04, DEL-06-01 | 3 | 2 | Order |
| `MOD-02` | DEL-02-01, DEL-04-03, DEL-02-02, DEL-03-01, DEL-02-03, DEL-02-05, DEL-05-01, DEL-05-02, DEL-05-03, DEL-02-04, DEL-07-01 | 11 | 5 | Order |
| `MOD-07` | DEL-02-01, DEL-05-01, DEL-05-02, DEL-06-01 | 4 | 3 | Order |
| `MOD-09` | DEL-04-01, DEL-03-03, DEL-02-01, DEL-04-03, DEL-02-02, DEL-02-03, DEL-02-05, DEL-05-01, DEL-05-02, DEL-05-03, DEL-04-04, DEL-02-04, DEL-04-05, DEL-06-01, DEL-06-02 | 15 | 5 | Directory lanes; shared files in order |
| `MOD-03` | DEL-04-03, DEL-02-04 | 2 | 2 | Order, with an assignment replay parity check |
| `MOD-08` | DEL-04-01, DEL-03-02, DEL-03-01 | 3 | 2 | Order |
| `MOD-10` | DEL-02-01, DEL-03-02, DEL-02-05, DEL-02-04 | 4 | 2 | Order |
| `MOD-04` | DEL-02-01, DEL-02-05, DEL-07-01 | 3 | 2 | Order |
| `MOD-05` | DEL-04-02, DEL-03-01, DEL-02-03, DEL-02-05, DEL-05-01, DEL-05-02, DEL-05-03, DEL-02-04, DEL-04-05, DEL-07-01, DEL-07-02, DEL-07-03 | 12 | 5 | Order; generated bindings and replay data regenerated and compared, never merged by hand |

**Open issues by type.**

| Type | Count | Issues |
|---|---|---|
| Resolved by the owner at Group 2 | 9 | G2-01–G2-08, G2-10 |
| `TBD` scope awaiting another party | 1 | G2-09 |
| Remaining check, landed in a Deliverable | 1 | G2-11 (`DEL-05-03`) |

## 11. Product Structure

**Form.** The full form is used, because the present structure is
provisional (`execution/PRODUCT_STRUCTURE.md`, "pending owner
ratification") and `v0.5.0` reshapes it. Work runs in more than one lane, so
the treatments are given.

**Rules for the division.**

- **Crates hold the boundaries.** Each Rust Module is one crate, so that
  Cargo's dependency graph holds the order (SOW-048). The core cannot name a
  harness because it does not depend on the adapters.
- **Dependencies point inward.** The core defines ports and depends on
  nothing. The tool plane, installs and adapters depend on it (`D-07`;
  `G2-02` approved).
- **A thin desktop assembly** (`MOD-10`) wires core, installs and adapters
  for desktop applications. A contained host that uses only `IF-14`
  compiles `MOD-09` without `MOD-08`'s archive and download dependencies.
- **Constructors are plain functions.** `chirality_engine::new` and `start`
  are free functions, not methods on a wrapper type. Rust's inherent-impl
  rule (E0116) forbids an `impl Engine` block outside the crate that defines
  `Engine`, so a wrapper would have to repeat every method.

### Modules, in dependency order

Each Module depends only on Modules listed above it.

| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Locations | Notes |
|---|---|---|---|---|---|---|---|---|---|---|
| MOD-06 | Harness runtimes | Runs the agent: Codex app-server, Claude Code and Antigravity, owned by other projects | Their insides; the product sees their wire, command line, stored history and release channels at each Tested Version | PKG-04 | - | Separate processes | external | yes | - | `PKG-04` answers for Tested Versions and changing them. The Minimum Versions are kept in `MOD-08` |
| MOD-01 | Verified Launch | Verifies an executable by digest and launches exactly the file it hashed, optionally inside a host launch wrapper, as a sealed supervised child in its own process group | Per-platform anchoring (descriptor, inode, Windows handle and Job Object), the launcher seam, wrapper composition, process-group start, cleanup and reaping | PKG-03 | - | Rust library | exists | yes | `crates/anchor` (from `crates/embedded`) | Keeps its ID. `DEL-03-03` carves `crates/anchor`. `DEL-06-01` removes the Codex contained engine left in `crates/embedded` |
| MOD-02 | Engine Core | Owns projects, threads, turns, the numbered events and snapshot, workflows, the person's part, capabilities, the turn-delivery queue, the routing index and assignment, through one typed API, and reaches harnesses only through its ports | Session and turn state, event numbering, routing and delivery, the shape of the API and its generated bindings, the operation declaration | PKG-02 | - | Rust library | exists | yes | `crates/core` (crate `chirality-engine-core`) | Keeps its ID. Its Codex parts and the Codex `Store` leave for `MOD-09`, and `MOD-03` merges into it. The routing index's layout is private and read only through it |
| MOD-07 | MCP Tool Plane | Serves tool namespaces to a supplier process over loopback stateless Streamable HTTP MCP, admitting each call only under its caller's turn lease | MCP protocol handling, the bearer, per-caller leases and attribution, bounds, request-ID reuse | PKG-05 | MOD-02 | Rust library (loopback listener) | proposed | yes | `crates/mcp`; `mcp` inside `crates/adapters` during phase 2 | `DEL-02-01` moves the existing `mcp` module with the adapters into `crates/adapters`, its interim home, with no change in behaviour and no Cargo cycle. `DEL-05-01` carves `crates/mcp` out of it in phase 3 |
| MOD-09 | Harness Adapters | Speaks each supplier's wire as an equal adapter beneath the core's ports, in standard and contained mode | Each supplier's wire, the frame transport and replay seam, history loading, subagent projection, access mapping, contained mode (`contained/`) | PKG-04 | MOD-01, MOD-02, MOD-06, MOD-07 | Rust library | proposed | yes | `crates/adapters` (`codex/`, `claude/`, `antigravity/`, `contained/`) | Carved from the present `crates/engine`. It does not depend on `MOD-08`. In phase 2 it also hosts `MOD-07`'s `mcp` module |
| MOD-03 | Thread Assignment | Codex-only thread assignment | Delivery, cursors and access ceiling on Codex | PKG-02 | MOD-02, MOD-09 | Rust submodule | retiring | yes | `crates/engine/src/assignment`; beside the Codex adapter in `crates/adapters` during phases 2–3 | `DEL-04-03` moves it beside Codex. `DEL-02-04` removes it into `MOD-02` |
| MOD-08 | Managed Installs | Installs, verifies, promotes, rolls back and leases each harness's releases in the shared folder, with Minimum and Tested Versions | The shared folder, release channels, checksum and version probe, staging and promotion, leases | PKG-03 | MOD-01, MOD-02, MOD-06 | Rust library | proposed | yes | `crates/install` | Carved from `crates/engine/src/harness` (install, folder, promote, stage, manage, http, extract, channel). Depends on `crates/anchor` from birth |
| MOD-10 | Desktop Assembly | Wires the core, managed installs and adapters into an engine for desktop applications, and implements the IF-01 launcher seam from `MOD-08` and `MOD-01` for standard sessions | Which adapters and install provider a desktop engine has, and how a managed (leased) or `path_override` (unleased) launch is composed | PKG-02 | MOD-01, MOD-02, MOD-08, MOD-09 | Rust library (host process) | proposed | yes | `crates/engine` (crate `chirality-engine`) | Plain constructors `chirality_engine::new` and `start`, with `MOD-02`'s API re-exported (IF-17). During phases 2–3 it wires `MOD-03` into the Codex adapter through IF-05 (§11 staged exceptions) |
| MOD-04 | Tauri IPC Adapter | Carries each engine operation over Tauri IPC and forwards events with marks | Command registry, ACL, event forwarding, app lifecycle | PKG-07 | MOD-02, MOD-10 | Rust / Tauri desktop host | exists | yes | `crates/tauri` | Calls `MOD-10`'s constructors |
| MOD-05 | Interface Package | Engine client, generated types, state, the interface parts and `StandardLayout` | Host transport, state reduction, layout and styles | PKG-07 | MOD-02, MOD-04 | TypeScript / React webview | exists | no | `packages/ui` | Unchanged root and exclusions. `src/testing/engine-data` ships |

**Recorded departures and staged exceptions.**

| From | To | Where | What | Ends with |
|---|---|---|---|---|
| MOD-02 | MOD-03 | `crates/engine/src/lib.rs` | Present wiring of `assignment::Assignments` as `EngineHooks` | The coupled core, when the wiring moves to `MOD-10` |
| MOD-03 | MOD-02 | One temporary `pub` store module in `crates/core` | During phases 2–3, `MOD-03` beside Codex reads `store::ThreadEntry` and `store::is_idle`. The coupled core names the final items in the departure row. The code carries no workaround comment | `DEL-02-04` deletes the module |
| MOD-10 | MOD-03 | `crates/engine` (assembly) | During phases 2–3 the assembly wires `assignment::Assignments` into the Codex adapter through IF-05. This is recorded as a temporary edge in the live `PRODUCT_STRUCTURE.md` | `DEL-02-04` removes `MOD-03` and the edge |
| MOD-02 | (IF-03 naming) | `crates/core` API | After the coupled core, `codex_home`, `codex_settings`, the single `account` and `models`, and dual `ThreadSummary` settings stay in IF-03 | `DEL-02-05` |

During phases 2–3, IF-05's provider is `MOD-09`.

**Second implementations kept on purpose, until their end condition.**

| Kept implementation | Parity check | End condition |
|---|---|---|
| Codex `chirality` namespace on `dynamicTools` (`MOD-03`, `IF-05`) beside application tools on MCP (after `DEL-05-02`) | `testkit::replay::assignment_access` and the other recorded assignment tests pass unchanged at every Deliverable | `DEL-02-04` serves `chirality` over the tool plane and replaces them with cross-harness recordings |
| `assignment/delivery.rs` beside `DEL-02-03`'s shared turn-delivery queue | The same assignment replays | `DEL-02-04` adopts the queue |
| Codex contained engine (`crates/embedded`, `IF-02`) beside contained mode on the unified stack | `crates/embedded/tests` (`embedded_recorded`, `embedded_memory`, `limits_props`) pass unchanged | `DEL-06-01` ports the memory checks, they pass on the shared stack, then it deletes the crate |

## 12. Interface Register

Grouped by provider. No consuming Deliverable is named.

| InterfaceID | ProviderModuleID | Kind | Offers | MustHold | DefinedBy | ChangeRule | Standing | Notes |
|---|---|---|---|---|---|---|---|---|
| IF-09 | MOD-06 | process | Codex app-server JSON-RPC over stdio | The engine speaks only what the Tested Version offers; recorded transcripts agree with it | `external:codex-0.174.0` | in step | exists | Moved from `0.171.0` by `DEL-04-01`. The Minimum Version is in `MOD-08` |
| IF-11 | MOD-06 | process | Antigravity `agy acp` over stdio | As IF-09 | `external:agy-1.5.22` | in step | exists | Tested Version observed in S2 |
| IF-12 | MOD-06 | process | Claude Code stream-JSON over stdio | As IF-09 | `external:claude-code-2.1.337` | in step | exists | Tested Version observed in S2 |
| IF-15 | MOD-06 | stored format | Claude Code's project-keyed JSONL session history under the supplier's profile | The engine reads it and never writes it. The layout read is the one at the Tested Version | `external:claude-code-2.1.337` | in step | exists | Read by the Claude Code adapter |
| IF-16 | MOD-06 | network | Each supplier's official release channel: release manifest, download, published digest, and the installed binary's `--version` output | A release is accepted only when its digest matches the channel's and its version probe answers the expected version | `docs/harnesses.md` §Release channels | in step | exists | Read by `MOD-08` |
| IF-01 | MOD-01 | cross-repository | `probe`, `Anchor` and the launcher seam. A launch returns a sealed `SupervisedChild` that only `Anchor::spawn` constructs. A test double sits behind a Cargo feature that is checked to be off in release builds. There is an optional host launch wrapper, and the held inode's canonical path is exposed before spawn | Nothing runs before its digest is checked, and the file hashed is the file run, also inside a wrapper. On macOS, `/.vol/<dev>/<ino>` runs the held inode, and a deny-by-default profile can allow exactly its canonical path. The wrapper binary (for example `/usr/bin/sandbox-exec`) is trusted by the host, outside this digest claim. Where a platform cannot establish this, the launch fails with a typed error. One supervisor ends the process group before it reaps the child, on requested Stop and on spontaneous death, and nothing else waits on the child. A turn-level Stop on the shared Codex app-server leaves other threads running | DEL-03-03 | versioned | exists | `DEL-03-04` adds the wrapper. Managed (leased) and `path_override` (unleased) launches are composed in `MOD-10` |
| IF-02 | MOD-01 | cross-repository | `EmbeddedEngine` and its types | As today until removed | `docs/embedding.md` | versioned | retiring | `DEL-06-01` removes it. `IF-14` replaces it |
| IF-03 | MOD-02 | cross-repository | Public Rust API and its generated TypeScript bindings, including the operation declaration, capability flags, the harness-neutral access type, tool namespaces and the external-server auth callback | Typed at every boundary with no hand-built JSON. Bindings equal a fresh `npm run bindings`. The API names no harness-specific behaviour beyond what a capability flag declares (after `DEL-02-05`) | DEL-02-01 | versioned | exists | Re-exported by `MOD-10` (IF-17). The staged naming exception is in §11 |
| IF-06 | MOD-02 | process | `chirality` namespace: `assign`, `message`, `threads`, `read`, `close`, on every harness | An assigned thread never starts above its assigner's access and rises only through the harness's own request. A nested `assign` from an identified subagent is refused. No transcript is stored | DEL-02-04 | free | exists | Provider moves from `MOD-03`. `docs/assignment.md` is rewritten |
| IF-13 | MOD-02 | extension point | Harness ports. `HarnessAdapter` covers open, prompt, steer, interrupt, fork, close, history, supplier requests and their answers, capability flags, access ceiling, subagent caller, standard or contained mode, and a typed event sink. `HarnessInstalls` covers install state and lifecycle operations only | The core reaches a harness only through these ports. Adapters emit through the sink and hold no direct `Store` handle, Codex included. The sink is bounded in both modes: in standard mode it waits, so no event is dropped and no session ends; in contained mode exhaustion goes to `TerminationCause`. No sequence-number callback is needed, because the core reads its own sequence before requesting history. An adapter declares only what its supplier offers. A supplier request reaches the person and its answer reaches the supplier unaltered. Launches come from the IF-01 launcher seam wired by `MOD-10`, never from `HarnessInstalls` | DEL-02-01 | free | proposed | A new adapter adds its own directory, but also edits shared places: the `Harness` enum in IF-03, configuration and `Harness::ALL`. Those are changes, shown by the coupled core's synthetic adapter |
| IF-10 | MOD-07 | process | `mcp::Bridge`: loopback stateless MCP per Codex app-server or native session, `0..N` namespaces, per-caller `begin` (`TurnLease`), `deactivate`, `close`, `start_raw` | Loopback only. The bearer is private, compared in constant time, and kept out of formatting, logs and engine persistence. A bearer that a supplier persists grants nothing once its bridge is closed: `DEL-05-02`'s examination shows an Antigravity session's old header has no authority after close and reopen. Discovery is allowed before the first prompt. The endpoint lives as long as its supplier process or session. Each call is admitted only under its caller's own active turn lease. A shared-process endpoint (Codex app-server) resolves the caller from `_meta.threadId` and refuses a missing or unknown one, never falling back to a default thread. A session-bound endpoint (Claude Code, Antigravity) takes thread and turn from its session's active lease, and attributes an unidentified subagent call to the parent thread (SOW-036). A call is refused after that turn's Stop, including a late body that crosses into the next turn. Thread, turn and project are typed on every admitted call. Raw arguments are kept as sent, duplicate keys included. Request-ID reuse is refused per `(caller, server, id)`. Encoding buffers are bounded, with their reservation stated. In a contained session, a refusal is reported to the `TerminationCause` owner. `close` returns once every handler has been dropped | DEL-05-01 | versioned | exists | Provider moves from `MOD-02`. One endpoint per Codex app-server serves the engine's namespaces for all its threads |
| IF-05 | MOD-09 | extension point | `EngineHooks`, the Codex adapter's hook for the `chirality` namespace during phases 2–3 | `MOD-03` implements it. It is wired once in `MOD-10`, as the temporary `MOD-10 -> MOD-03` edge in the live `PRODUCT_STRUCTURE.md`, and the Codex adapter reaches `MOD-03` nowhere else. An application cannot take the reserved namespace | DEL-04-03 | free | retiring | Provided by `MOD-02` (`crates/engine/src/hooks.rs`) until the coupled core. `DEL-04-03` moves it beside Codex. `DEL-02-04` removes it |
| IF-14 | MOD-09 | cross-repository | Contained session on any harness over the host's launch and frame transport: limits, a computable memory bound, catalog policy, typed refusals and item classes, `TerminationCause`, and per-harness guarantees | It shares MOD-02's core types, IF-01, IF-10 and the MOD-09 adapters, and keeps its own `Store`-free bounded event ring in place of IF-13's `EventSink` and `Gate`, which hold the desktop `Store`; it bypasses the desktop store, snapshot, numbered events and `chirality`. Memory is reserved at start and never grown; channels and MCP encoding buffers count in it. The frame transport lets a host prescan frames. Anything outside the catalog ends the session, including an unavoidable supplier built-in when it is invoked, and a bridge refusal reaches the one cause owner. There is one terminal cause with fixed precedence, so a host cause of higher priority still wins, readable after close. There are no external MCP servers. Per-harness guarantees state supplier facts such as Antigravity's `0o600` live-session database | DEL-06-01 | versioned | proposed | Replaces `IF-02`. Whether it also requires a sealed `Anchor` launch proof stays in `G2-09` |
| IF-04 | MOD-08 | stored format | Managed-harness shared folder | `active.json` changes only by atomic rename under `.lock`. A leased version is never pruned. Promoted releases are read-only and, for Codex, match `.verified.json` before launch | `docs/harnesses.md` §The shared folder | frozen | exists | Provider moves from `MOD-02`. Version records stay outside the frozen layout, or are versioned first |
| IF-17 | MOD-10 | cross-repository | Crate `chirality-engine`: the constructors `chirality_engine::new` and `start`, and the re-export of IF-03 | A desktop application gets a complete engine from one crate at one revision. The constructors are plain functions | DEL-02-01 | versioned | proposed | Replaces `Engine::new` and `Engine::new_with_native_options` |
| IF-07 | MOD-04 | cross-repository | One `engine:<method>` command per IPC-callable operation, the event channel with marks, the `allow-engine` permission set | Commands, `COMMANDS`, the permission set and the interface client are generated from the one operation declaration in `IF-03`, and nothing is kept by hand | DEL-07-01 | versioned | exists | — |
| IF-08 | MOD-05 | cross-repository | `@chirality/engine-ui` exports | Packs and builds in a clean consumer. The parts use nothing the engine does not expose. No tests are packed | `packages/ui/package.json` | versioned | exists | — |

## 13. Allocation

A landing is recorded against the Module in the target. Until the carving
Deliverables land, the code of `MOD-07`, `MOD-08`, `MOD-09` and `MOD-10`
sits in `crates/engine`.

| DeliverableID | Lands in |
|---|---|
| DEL-01-01, DEL-01-02, DEL-01-03 | none (completed) |
| DEL-01-04 | none |
| DEL-02-01 | MOD-02 changes (own crate; defines IF-13; IF-03 kept as is); MOD-09 changes (carved; Claude Code and Antigravity onto IF-13); MOD-07 changes (`mcp` moves into `crates/adapters` as its interim home); MOD-10 adds (assembly; defines IF-17); MOD-04 changes (constructor calls) |
| DEL-04-03 | MOD-09 adds (Codex adapter; IF-05 provider); MOD-02 removes (Codex session and `Store`); MOD-03 changes (moves beside Codex) |
| DEL-02-02 | MOD-02 changes (routing index); MOD-09 removes (`harness-threads.json` index) |
| DEL-02-03 | MOD-02 changes (IF-03, IF-13, queue); MOD-09 changes (declarations); MOD-05 changes (generated bindings) |
| DEL-02-05 | MOD-02 changes (IF-03); MOD-04 changes; MOD-05 changes (generated bindings; client and parts); MOD-09 changes; MOD-10 changes |
| DEL-02-04 | MOD-02 changes (assignment; IF-06; routing fields); MOD-02 removes (temporary store module); MOD-03 removes; MOD-09 changes (removes IF-05 and `chirality` `dynamicTools`); MOD-10 changes (wiring); MOD-05 changes (generated bindings; assignment replay data) |
| DEL-03-01 | MOD-08 changes; MOD-02 changes (IF-03 version fields); MOD-05 changes (generated bindings) |
| DEL-03-02 | MOD-08 adds; MOD-10 changes (launcher wiring); MOD-10 removes (install code) |
| DEL-03-03 | MOD-01 changes (own crate; defines the launcher seam and supervisor in IF-01); MOD-09 changes (all adapters onto `MOD-01` pipes and the frame transport seam) |
| DEL-03-04 | MOD-01 changes (IF-01 wrapper) |
| DEL-04-01 | MOD-06 changes (IF-09 Tested Version); MOD-09 changes (protocol types); MOD-08 changes (Codex minimum) |
| DEL-04-02 | MOD-05 changes (shipped replay data in `src/testing/engine-data`) |
| DEL-04-04 | MOD-09 changes |
| DEL-04-05 | MOD-09 changes; MOD-05 changes (replay data) |
| DEL-05-01 | MOD-07 adds (carves `crates/mcp` out of `crates/adapters`; defines the IF-10 changes); MOD-02 changes (IF-03 namespaces, project on calls); MOD-09 changes (endpoint per app-server or session); MOD-05 changes (generated bindings) |
| DEL-05-02 | MOD-02 changes (IF-03 `AppTool` per-tool approval field; IF-13 per-tool pre-approval capability); MOD-09 changes (Codex and Claude Code MCP wiring and per-tool approval; elicitation; removes application `dynamicTools`); MOD-07 changes (caller from `_meta`); MOD-05 changes (generated bindings; replay data) |
| DEL-05-03 | MOD-02 changes (IF-03 callback and capability flag); MOD-09 changes (wiring per adapter); MOD-05 changes (generated bindings) |
| DEL-06-01 | MOD-09 changes (defines IF-14; `contained/`; Codex contained mode); MOD-07 changes (refusal reporting); MOD-01 removes (Codex contained engine, IF-02) |
| DEL-06-02 | MOD-09 changes |
| DEL-07-01 | MOD-02 changes (operation declaration); MOD-04 changes (IF-07); MOD-05 changes (generated bindings and client) |
| DEL-07-02 | MOD-05 changes |
| DEL-07-03 | MOD-05 changes |

**Treatments of contended Modules.** Each order below is the order in §8 and
in the phase hints.

- **`MOD-01` — order.** `DEL-03-03`, then `DEL-03-04`, then `DEL-06-01`. The
  removal in `DEL-06-01` is examined against IF-01.
- **`MOD-02` — order.** The coupled core, then `DEL-02-02`, `DEL-03-01`,
  `DEL-02-03`, `DEL-02-05`, `DEL-05-01`, `DEL-05-02`, `DEL-05-03`, `DEL-02-04`
  and `DEL-07-01`. A change from outside `PKG-02` is examined in its review
  against the `MustHold` of IF-03 and IF-13.
- **`MOD-07` — order.** `DEL-02-01` (interim move, no change in behaviour),
  then `DEL-05-01`, `DEL-05-02` and `DEL-06-01`. The changes from outside
  `PKG-05` are examined against IF-10.
- **`MOD-09` — directory lanes.** `codex/`, `claude/`, `antigravity/` and
  `contained/` are lanes.
  - **Parallel work.** Deliverables that write only disjoint lanes may run in
    parallel: `DEL-04-01` and `DEL-04-03` (`codex/`); `DEL-04-05` (`claude/`,
    `antigravity/`); `DEL-06-01` and `DEL-06-02` (`contained/` with their
    adapters, one after the other).
  - **Serialised.** Edits to shared files (`mod.rs`, the frame transport
    seam, `contained/`) and to the `Harness` enum in IF-03 follow the stated
    order. That makes the cross-lane Deliverables serial: `DEL-03-03`,
    `DEL-02-01`, `DEL-02-02`, `DEL-02-03`, `DEL-02-05`, `DEL-05-01`,
    `DEL-05-02` (`codex/`, `claude/` and the shared capability declaration),
    `DEL-05-03`, `DEL-04-04` and `DEL-02-04`.
- **`MOD-03` — order.** `DEL-04-03`, then `DEL-02-04`. Until `DEL-02-04`, the
  assignment replays pass unchanged. The move in `DEL-04-03` is examined
  against IF-06.
- **`MOD-08` — order.** `DEL-04-01`, then `DEL-03-02`, then `DEL-03-01`. Each
  is examined against IF-04.
- **`MOD-10` — order.** `DEL-02-01`, then `DEL-03-02`, `DEL-02-05` and
  `DEL-02-04`.
- **`MOD-04` — order.** `DEL-02-01`, then `DEL-02-05`, then `DEL-07-01`.
- **`MOD-05` — order.** `DEL-04-02`, `DEL-03-01`, `DEL-02-03`, `DEL-02-05`,
  `DEL-05-01`, `DEL-05-02`, `DEL-05-03`, `DEL-02-04`, `DEL-04-05`,
  `DEL-07-01`, `DEL-07-02`, `DEL-07-03`.
  - Generated bindings are regenerated by `npm run bindings`, held by the
    zero-drift check, and never merged by hand.
  - Replay data in `src/testing/engine-data` is written by the engine's
    export, never merged by hand, and checked by the `interface_data`
    comparison.

**Shared things outside the product structure.**

| Shared thing | Kind | Deliverables | Treatment |
|---|---|---|---|
| Workspace `Cargo.toml` members | authored | DEL-03-03 (`crates/anchor`), DEL-02-01 (`crates/core`, `crates/adapters`), DEL-03-02 (`crates/install`), DEL-05-01 (`crates/mcp`), DEL-06-01 (removes `crates/embedded`) | The stated order. Each Deliverable adds or removes only its own member lines |
| `Cargo.lock`, `packages/ui/package-lock.json` | generated | any | Regenerated by Cargo and npm, never merged by hand |
| `packages/ui/src/engine/bindings`, `types.ts`, and `commands.ts` after DEL-07-01 | generated (inside `MOD-05`) | the `MOD-05` landings in Allocation | Regenerated by `npm run bindings`. The zero-drift check holds them. The coupled core also compares them with the pre-move bytes |
| Recorded supplier frames and Codex transcripts | reference data | DEL-04-01 captures Codex; DEL-04-02 captures all three; DEL-05-02 and DEL-06-01 recapture | Recapturing is a reference-data change named in that Deliverable. The coupled core must replay them unchanged |
| Conformance scenarios | authored | DEL-04-02 creates; later Deliverables add | One file per scenario. The runner reads the folder, so adding a scenario edits no shared file |
| `.github/scripts/safety-scan.mjs` (its floor of 16 core modules), its gate-attack test (`OBJ-003`), and `AGENTS.md` | authored | `PKG-02`, in a small pre-cut change ahead of `{DEL-02-01, DEL-04-03}` | A transitional path check enforces the same floor of 16 on `crates/engine/src/` while `crates/core/src/` does not exist, and on `crates/core/src/` once it does. The floor is never weakened, and the move never edits its own gate. `DEL-01-04` deletes the scanner once `MOD-03` has retired |
| `.github/scripts/*`, `.github/workflows/*` (including `thin-path.mjs` stage names) | authored | Module-carving Deliverables, DEL-01-04 | Each carving Deliverable keeps the present checks passing. `DEL-01-04` replaces the parsers last, and moves `changed-lines.mjs`'s product-line classification (which imports `rust-modules.mjs`) onto native data first |
| `.github/scripts/product-structure.mjs` and the live `execution/PRODUCT_STRUCTURE.md` | authored | setup; every Module-changing Deliverable | Setup places this structure. The parser rejects a `DEL-XX-YY` definer and requires Locations to resolve to tracked files, so at setup the live file keeps present Locations and existing-artifact definers. Each carving or Module-changing Deliverable corrects its Module's row, Locations and definer path in the change that makes them true (`AGENTS.md`), so CI never sees a Location that does not exist |
| The `bindings` script in `packages/ui/package.json` and its assertion in `checks.yml` | authored | DEL-02-01 | Both are retargeted together when the API types leave `crates/engine` |
| Thin path (`crates/tauri/tests/thin_path.rs`, `thin-path.mjs`) | authored | DEL-07-01 | Today it calls `Engine` directly with `tools: None`. `DEL-07-01` makes it start through Tauri IPC (IF-07) and observe an application tool call |
| `docs/PRD.md`, `AGENTS.md`, `docs/harnesses.md`, `docs/assignment.md`, `docs/embedding.md` | authored | the Deliverable whose change they describe | Each Deliverable updates the Standing and wording it changes, in the same change. `DEL-03-01` removes the "pin" wording (`G1-02`) |

## 14. Examination and Integrated Path

Each check below can be run repeatedly while the work is under way.
Real-runtime runs are local and at release. Pull requests replay recorded
frames (SOW-008; `G2-08` approved).

| DeliverableID | Expected examination and what it observes | Cheap |
|---|---|---|
| DEL-01-01, DEL-01-02, DEL-01-03 | Completed. Their accepted examinations stand, by reference to each one's `ScopeOfWork.md` under `execution/PKG-01/` | yes |
| DEL-01-04 | The gate-attack suite runs on the new checks: a crate dependency against the order fails, and a source file over the limit fails. The present tree passes. `changed-lines.mjs` selects the same product lines before and after. The removed parsers are gone | yes |
| DEL-02-01 + DEL-04-03 | Shared check of the coupled core, below | yes |
| DEL-02-02 | After a restart, every thread opens on its harness. The index holds no message text. Pre-`v0.5.0` entries and externally created Codex root threads do not appear. Engine-created forks and Codex subagent descendants do | yes |
| DEL-02-03 | The snapshot shows each adapter's capability flags. A Send during a running turn on a harness without `steer` arrives after the turn ends. The queue keeps sender and FIFO order, is cancelled on close and archive, and sends no report on a report. The assignment replays still pass | yes |
| DEL-02-05 | Bindings and the consumer check show no Codex-specific field or operation. Every harness starts and sends through the same operations | yes |
| DEL-02-04 | Recorded cross-harness assignment (assign, message, read, report, close) for each pair of harnesses. End to end, an assigned thread starts at or below its assigner's ceiling. A nested `assign` from a Codex subagent is refused. A pre-approved `chirality` tool needs no prompt. `MOD-03`, `IF-05`, the temporary store module and the last standard-session `dynamicTools` are gone | yes |
| DEL-03-01 | The version tests: a release below the minimum is refused. The tested version is reported for each harness | yes |
| DEL-03-02 | The install tests pass in the new crate. A shared folder written at `v0.4.0` reads and promotes unchanged. A managed launch holds its lease; a `path_override` launch runs unleased | yes |
| DEL-03-03 | The `Anchor` tests pass. A supplier's grandchild is gone after a requested Stop and after the supplier dies on its own, and only the supervisor reaps. A release build fails if the test-double feature is on. Recorded Claude Code and Antigravity frames replay through the frame transport seam | yes |
| DEL-03-04 | On macOS, `/.vol/<dev>/<ino>` runs through `sandbox-exec` under a deny-by-default profile allowing the canonical inode path. A decoy at the original pathname is denied | yes |
| DEL-04-01 | Every recorded Codex test passes on data captured at `0.174.0`, and the protocol types are regenerated | yes |
| DEL-04-02 | The same scenarios pass on each of the three runtimes, and their recorded frames replay in pull requests. `interface_data` fails when committed replay data differs from what the current adapters produce from the recorded frames, for every harness | yes |
| DEL-04-04 | At the adapter port, a thread opened with a target harness and an assigner's ceiling starts at or below it on each harness. A pair whose access settings are unknown or not comparable is handled as stated | yes |
| DEL-04-05 | Claude Code: fork at a message, a child's read and a child's Stop are each verified directly; task frames become subagent items. An Antigravity subagent shows as one tool call | yes |
| DEL-05-01 | On a shared-process endpoint (Codex), concurrent threads in different projects are each admitted under their own lease, a subagent's call is admitted under its own turn after its parent's turn has ended, and a missing or unknown `_meta.threadId` is refused. On a session-bound endpoint (Claude Code, Antigravity), thread and turn come from the session lease, and an unidentified subagent call is attributed to the parent thread. A late body that crosses Stop into the next turn is refused. Equal request IDs from two callers are both admitted, and a repeat from one caller on the same tool server is refused. Admission survives an app-server restart. The allocation baseline is recorded | yes |
| DEL-05-02 | Codex calls application tools over MCP after start, resume and fork, and from a subagent. An `AppTool` marked pre-approved needs no prompt on Codex and Claude Code, and a harness without the setting declares so. Other Codex tools raise an elicitation that reaches the person. On Codex and Claude Code no bearer is on disk. An Antigravity session's old bridge header grants nothing after close and reopen. Application tools no longer use `dynamicTools`, and the assignment replays still pass | yes |
| DEL-05-03 | A stub external server receives a fresh header per session on Codex and Claude Code, including on an already-loaded Codex thread. Antigravity gets a typed refusal before the callback is called, while an unauthenticated server still works. External servers are offered to standard sessions only | yes |
| DEL-06-01 | The ported memory checks, counting allocations across threads through exhaustion, close and final drop, pass on the shared stack. On Codex, a contained session ends with the expected cause when an out-of-catalog tool is called, when a bridge refusal occurs, and when an unavoidable built-in is invoked; a host cause of higher priority still wins. No external server reaches it. Then `crates/embedded` is gone | yes |
| DEL-06-02 | The same contained scenario, with no external server, passes on Claude Code and Antigravity. The per-harness guarantees are stated in IF-14 | yes |
| DEL-07-01 | The generated lists equal one another. A synthetic second operation added in one place is invoked end to end through the typed `EngineClient` and the ACL in `engine.toml`. The thin path starts through Tauri IPC and observes an application tool call | yes |
| DEL-07-02 | Interface tests on engine data per harness cover install, Cancel, update, roll back and Apply | yes |
| DEL-07-03 | Interface tests on engine data per capability show actions offered or withheld. The consumer check composes parts outside `StandardLayout` | yes |

**Objectives.**

| ObjectiveID | Check | Carrier |
|---|---|---|
| OBJ-001–OBJ-003 | As accepted for `PKG-01` | PKG-01 |
| OBJ-004 | The conformance suite passes identically on all three adapters. `MOD-02` has no dependency on `MOD-09` in `cargo metadata`. After `DEL-02-05`, every harness is reached through the same operations, and behaviour differs only where a capability flag declares it. The public `Harness` enum and `Harness::ALL` remain in IF-03 | DEL-04-02; DEL-02-05; DEL-01-04 |
| OBJ-005 | §5.1 on each harness: interface tests on engine data. The owner's live check at release | DEL-07-02; owner |
| OBJ-006 | §5.2 on each harness: a tool is called during a turn and refused after Stop, with the project set | DEL-05-02 |
| OBJ-007 | §5.3 on each harness: the contained scenario | DEL-06-02 |
| OBJ-008 | §5.4: recorded cross-harness assignment, plus interface tests for fork, diffs and subagents | DEL-02-04; DEL-07-03 |
| OBJ-009 | §5.5: the conformance suite and PR replay at each Tested Version, with the `interface_data` comparison for every harness | DEL-04-02; then `PKG-02` at each later change |
| OBJ-010 | Bindings zero-drift, the consumer check, and the native boundary and size checks | DEL-01-04 |

**Thin end-to-end path.** An application composes `EngineClient`. A thread
starts on a harness through the Tauri adapter. During the turn the agent
calls one application tool over the tool plane. The numbered events reach the
interface's store.

- **Carrier.** `PKG-02` is the integration owner. `thin-path.mjs` (`PKG-01`)
  runs it.
- **Extension.** The present thin path is Codex-only, calls `Engine`
  directly and gives no tools. `DEL-07-01` makes it start through Tauri IPC
  (IF-07) and observe an application tool call.
- **Replay data.** `PKG-02` carries the `interface_data` comparison that
  `DEL-04-02` extends to every harness: recorded supplier frames, through the
  current adapters, to the committed interface replay data. A stale capture
  fails.

**Coupled core: {`DEL-02-01`, `DEL-04-03`}.**

- **What it is.** An API-preserving move plus the split of the Codex `Store`.
- **Integration owner.** `PKG-02`.
- **Decisive checks.**
  - The generated TypeScript equals the pre-move bytes, and equals a fresh
    generation.
  - The recorded Codex replays and the assignment replays pass unchanged.
- **Also in the shared check.**
  - The conformance suite and `interface_data` pass on all three harnesses.
  - A synthetic test-only adapter registers, then delivers and answers a
    supplier request. Every shared edit it needed is listed (the `Harness`
    enum, configuration, `Harness::ALL`).
- **Why separate checks would not serve.** IF-13 must fit two shapes at once:
  Codex's shared app-server (restart, thread listing, fork, steer) and the
  session-per-thread native harnesses.

## 15. Open Issues

**Group 1 issues (resolved; see `D-01`).**

| ID | Issue | Bears on | Proposed handling |
|---|---|---|---|
| G1-01 | PRD §9 still marks `OQ-001` (Codex on stateless MCP) and `OQ-002` (subagent visibility) open. S2 gives the evidence, but no owner decision on them is on record | SOW-027, SOW-032, SOW-036, SOW-037 | Owner closes both at Checkpoint Group 1, or says what remains. `OQ-002` answered (`DEL-04-05`) |
| G1-02 | The PRD and the code disagree with S1.1. REQ-020 says "pinned or reference supplier runtime"; `IF-09` is `external:codex-0.171.0`; `docs/harnesses.md` §Reference versions names a Codex pin; `AGENTS.md` lists "Codex supplier pin" as high-consequence. Per `AGENTS.md`, the PRD needs changing | SOW-020, SOW-045 | A follow-on PRD/`AGENTS.md` edit outside this decomposition, or the owner says S1.1 governs until then |
| G1-03 | `OQ-003`–`OQ-005` were decided after acceptance (S1.4), and PRD §9 still marks them open. This decomposition carries them as supporting inputs, not as basis | SOW-016, SOW-017, SOW-030, SOW-034, SOW-035, SOW-053 | Owner confirms they are carried this way, or asks for a PRD amendment first |
| G1-04 | Retiring `crates/embedded`'s contained engine removes `IF-02`. `IF-01` (`Anchor`) is defined in `crates/embedded/src/probe.rs`, so `Anchor` needs a new home. `SWBPIPE` consumes `IF-02` at a pinned revision, and §6 allows the break | SOW-022, SOW-023, SOW-039 | Group 2 places `Anchor` and the removal order. `SWBPIPE`'s migration timing is its own |
| G1-05 | SOW-047 and SOW-048 rest on Goal 5 and §7 in general, not on a numbered requirement | SOW-047, SOW-048 | Owner confirms `IN`, or makes them `TBD` |
| G1-06 | Minimum Versions for Claude Code and Antigravity are not recorded (`docs/harnesses.md`: "Recorded at qualification"). The probes ran `claude 2.1.337` and `agy 1.5.22` | SOW-020, SOW-045 | Micro-check: record the floors and Tested Versions before Group 2 Deliverables name them |
| G1-07 | The PRD does not say how "strict catalog-only" treats tools a supplier keeps after restriction (Codex: `request_user_input` and three MCP-resource stubs; Antigravity: `list_resources`, `read_resource`, `manage_task`, `call_mcp_tool`) | SOW-038 | Owner states the rule, or Group 2 carries it as a `TBD` examination |
| G1-08 | Two micro-checks are still owed: whether Codex `0.174.0` writes `http_headers` into its session files, and whether it offers per-server MCP approval configuration. Also, how a fresh per-session header behaves when an already-loaded thread is resumed and keeps its live MCP connection | SOW-066, SOW-067, SOW-028, SOW-030 | Probe against `0.174.0` with a scratch profile before Group 2 |
| G1-09 | SOW-063–SOW-065 depend on choices the contained host has not written | SOW-063, SOW-064, SOW-065 | Stay `TBD`; each takes a Package home at Group 2 |

**Group 2 issues.**

| ID | Issue | Resolution |
|---|---|---|
| G2-01 | The status of SOW-067 | Resolved: IN (owner decision 4). `DEL-05-02` and `DEL-02-04` carry it |
| G2-02 | Dependencies pointing inward through ports | Resolved: approved (owner decision 5) |
| G2-03 | Contention in `MOD-09` | Resolved: thin assembly `MOD-10` and directory lanes in `MOD-09` (owner decision 1) |
| G2-04 | The four L Deliverables | Resolved: the approved revision keeps exactly these four as exceptions. Owner decision 1 splits out `DEL-03-04` and `DEL-02-05` so that every other Deliverable stays S or M |
| G2-05 | Whether Codex `0.174.0` accepts `dynamicTools` | Resolved: confirmed by probe (S2b) |
| G2-06 | Thread records from `v0.4.0` | Resolved: dropped. Externally created Codex root threads are excluded. Engine forks and Codex subagents are kept (owner decision 5; `DEL-02-02`) |
| G2-07 | Crate names | Resolved by the structure: `crates/core`, `crates/mcp`, `crates/install`, `crates/adapters`, `crates/anchor`, and `crates/engine` (`chirality-engine`) as the assembly |
| G2-08 | Real-runtime runs local and at release; pull requests replay | Resolved: approved (owner decision 5) |
| G2-09 | SOW-063–SOW-065 stay `TBD` under `PKG-06` until `SWBPIPE`'s new PRD chooses its rule. The same holds for whether IF-14 requires a sealed `Anchor` launch proof or accepts the host's own transport | Open: awaits the contained host |
| G2-10 | Bearer persistence on Antigravity | Resolved: option A (owner decision 3). Antigravity declares `external_mcp_auth: false` and gets a typed refusal before the callback, and SOW-066 is rewritten |
| G2-11 | Header freshness and revocation on an already-loaded Codex thread | The engine's namespaces are resolved by one endpoint per app-server (`DEL-05-01`). The external-server remainder is checked in `DEL-05-03` |

## 16. Decision Log

| ID | Decision | Basis |
|---|---|---|
| D-01 | **Group 1 issues resolved.** G1-01–G1-03: the post-PRD directions govern directly, and PRD wording follows in `v0.5.0` work (`DEL-03-01` and the docs treatment). G1-04: `Anchor` gets its own crate (`DEL-03-03`) and `IF-02` retires (`DEL-06-01`). G1-05: SOW-047 and SOW-048 are IN. G1-06: Tested Versions are those in S2. G1-07: the stubs are documented in IF-14. G1-08: see `D-02`. G1-09: see `G2-09` | Owner, PR #47 Checkpoint Group 1 |
| D-02 | **SOW-066 set from `TBD` to IN.** It was rewritten by `D-16` | G1-08; REQ-008 |
| D-03 | **`PKG-01` kept.** It takes SOW-046 and SOW-048 as `DEL-01-04`, because its domain is the gate | Packages are domains, not phases |
| D-04 | **`MOD-01` keeps its ID** as Verified Launch. The Codex contained engine is removed, and `IF-02` retires for `IF-14` | S1.2; PRD §3 |
| D-05 | **`MOD-03` merges into `MOD-02`.** It sits beside Codex during phases 2–3 (§11) | S1.3, S1.4 `OQ-003`; SOW-048 |
| D-06 | **Present `MOD-02` divided by crate:** core (`MOD-02`), tool plane (`MOD-07`), installs (`MOD-08`), adapters (`MOD-09`) and desktop assembly (`MOD-10`) | product-structure.md §What to propose; SOW-048 |
| D-07 | **Dependencies point inward through ports (IF-13).** The core depends on nothing | Owner decision 5 |
| D-08 | **Coupled core {`DEL-02-01`, `DEL-04-03`}**, as an API-preserving move plus the Codex `Store` split | §14 |
| D-09 | **The host launch wrapper is folded into IF-01**, and the external-server auth callback into IF-03 | The fewest Interfaces |
| D-10 | **No separate PRD-sync Deliverable.** Each Deliverable updates the documents it changes | Contract: no invention |
| D-11 | **Order and depth examination.** A separate reader examined `bb4b8bd`. All ten findings were integrated in `610c3a6`. No Order or Depth grid is committed | product-structure.md §Examine the proposal |
| D-12 | **One `MOD-02` order everywhere** | Examination, order 1 |
| D-13 | **`dynamicTools` removed in three guarded steps** (§11) | Examination, order 2 |
| D-14 | **Supplier boundaries registered** (IF-15, IF-16). The routing index stays private to `MOD-02` | Examination, depth 10 |
| D-15 | **One launch supervisor in `MOD-01`** (IF-01) | Examination, depth 8 |
| D-16 | **Owner's Group 2 decisions**, after the owner's own second-opinion dialog, two independent cross-model coherence reviews and live probes (S2b). Owner's words: "1. approved. 2. approved. 3. approve option A + the SOW-066 rewrite. 4. approved to set SOW-067 to IN. 5. Approved. Proceed accordingly." Applied as follows: 1. thin desktop assembly `MOD-10`, with `DEL-03-04` and `DEL-02-05` split out; 2. SOW-039 restated; 3. Antigravity `external_mcp_auth: false`, with a typed refusal before the callback, and SOW-066 rewritten; 4. SOW-067 set IN; 5. `G2-06` (drop pre-`v0.5.0` and externally created Codex root threads, keeping engine forks and Codex subagents), `G2-02` (ports point inward) and `G2-08` (local and release live runs, replay in PRs) | PR #47, Checkpoint Group 2 decisions |
| D-17 | **Phase 1 reordered.** `DEL-03-03` (Anchor, launcher seam, supervisor, frame transport) comes before `DEL-04-02`, so all three harnesses replay in pull requests and `crates/install` depends on `crates/anchor` from birth. The host wrapper is a separate Deliverable, `DEL-03-04`, in phase 5 | Owner decision 1 |
| D-18 | **Staged exceptions recorded** (§11): the temporary `pub` store module for `MOD-03` until `DEL-02-04`, and the IF-03 harness naming until `DEL-02-05` | Owner decision 1 |
| D-19 | **Group 3 audit Round 1 repair** (Neon: pass with notes; Astra: revise, seven findings) on `5d2b8e2`. Changes: a transitional floor in `safety-scan.mjs`; `mcp`'s interim home in `crates/adapters`; IF-10 attribution for shared-process and session-bound endpoints; SOW-030 and IF-10 persistence qualified; `DEL-05-02` lands in `MOD-02` and spans lanes; bindings recorded as `MOD-05` landings; `OBJ-004` wording; the completed-Deliverable examination row; IF-05's staged contract; and prose fixes. No policy changed | Group 3 audit Round 1 |

## 17. Companion Inventory

| File | Package role | Description |
|---|---|---|
| `execution/_Decomposition/DECOMPOSITION.md` | working surface | This document |
| `execution/_Decomposition/ScopeLedger.csv` | authoritative companion register | Every Scope Item with its one Package home, Deliverables, Objectives and open-issue flag |
| `execution/_Decomposition/Deliverables.csv` | authoritative companion register | Every Deliverable with type, artifacts, coverage, objectives, envelope and phase hint |
| `execution/_Decomposition/ContextBudgetQA.csv` | authoritative companion register | Envelope, risk and recommended action per Deliverable |

The registers are authoritative for their content. Where this document
summarises them, the CSVs govern. There is no derived publication artifact.

## 18. Group 3

Final audit:

- **Round 1 on `5d2b8e2`.** Neon: pass with notes. Astra: revise, seven
  findings. They were repaired in `9f5021c` and `7a1ba26` (`D-19`).
- **Round 2 on `7a1ba26`.** A fresh Astra confirmed six of the seven
  findings resolved, and every mechanical validator passed.
- **Integration.** One wording alignment on `OBJ-004` remained. It is
  resolved in this revision under Agent 0's integration authority after two
  rounds.

The package is ready for the owner to confirm the audited commit and decide
Checkpoint Group 3.
