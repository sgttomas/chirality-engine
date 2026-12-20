# Chirality Engine toward v1.0

> **Historical decomposition.** The [closeout decision](../../CLOSEOUT.md)
> supersedes the plan for further development. The original scopes,
> evidence and unresolved items remain available for reference.

## Conditional turn admission

The [eight comparisons](https://github.com/sgttomas/chirality-engine/pull/122) are integrated
at [efe1790](https://github.com/sgttomas/chirality-engine/commit/efe17905858352ee0a685675f9424fa5e3061d55).
The earlier proposal and audit below describe their own revision. The current
registers add one IN item, SOW-150, and one Deliverable, DEL-02-06, under
PKG-02. That brings the working registers to 150 items (120 IN, 18 OUT,
12 TBD) and 35 Deliverables. All previous IDs and mappings stand.
DEL-02-05 keeps the common start and ordinary send on all harnesses
and extends its parity check to the new condition.
The [allocation](../PRODUCT_STRUCTURE.md#6-conditional-turn-admission)
names the affected Modules and Interfaces.

A host can keep a question until a conversation looks idle. Another sender
can already be starting a turn there. Ordinary send can then join the two
questions in one turn or leave the second waiting inside Engine. The host
may need to withdraw the second before it goes or to ask about a different
selection under a separate turn. Rechecking a snapshot cannot reserve the
thread. See the [overlap](../../crates/engine/src/testkit/indication.rs)
and [concurrent sends](../../crates/engine/src/testkit/admission.rs).

Give the host an explicit choice to start a turn in an existing standard
conversation only if idle. Check the selected project and thread together.
Decline the conditional request on a busy thread without steering,
queueing or sending its message. Return the actual turn ID on acceptance.
The host decides whether to try again, pairs work with the turn and
checks authority before use. A missing reply leaves acceptance uncertain.

An accepted turn can receive later instructions. Neither its ID nor a
supplier's choice of a valid reference proves which question motivated a
call. A host must withhold work it cannot match. An incoming source can
still substitute a different permitted destination before Engine sees it.
No cross-application channel, permission, stored association, or change to
a contained session follows.

## Basis for the earlier comparison work

> **Later setup note · [PR #108](https://github.com/sgttomas/chirality-engine/pull/108).**
> [PR #107](https://github.com/sgttomas/chirality-engine/pull/107) records Group 3 acceptance.
> The pending wording and 2026-12-13 results below describe the
> [audited basis integrated at e56638b](https://github.com/sgttomas/chirality-engine/tree/e56638bd99a174546931b784157836cbda6dc78c/execution/_Decomposition).
> Setup reconciles its 78 scope and eight objective omissions in existing
> frontmatter. Separately, the current registers add DEL-04-02 alongside
> DEL-04-01 for SOW-045 evidence. See [current allocation](../PRODUCT_STRUCTURE.md#5-current-allocation-for-the-eight-comparisons).
> [PR #109](https://github.com/sgttomas/chirality-engine/pull/109) at
> `f09ea3501e27310ac8c456cc6c78cc1445d6ad6d` separately proposes the
> IF-06 and MOD-10 correction, including the [assembly comment at e56638b](https://github.com/sgttomas/chirality-engine/blob/e56638bd99a174546931b784157836cbda6dc78c/crates/engine/src/lib.rs#L115).
> Existing criteria and the checkpoint record stand.

**Working surface · Group 3 candidate · final owner acceptance pending**

Eight bounded comparisons would test where hosts can reuse existing
Engine contracts and where a guarantee is missing. These examples are
unbuilt and confined to tests. The product structure stays unchanged. Any extension
would need its own decision based on the gap observed.

## Decision log

[PR #107](https://github.com/sgttomas/chirality-engine/pull/107) holds
Ryan's decisions at the exact commits below.

| Group | Accepted commit | Decision and effect |
|---|---|---|
| 1 | [`696115f0a60c3f1bb3e2b3d27bfd6d127ffe66ca`](https://github.com/sgttomas/chirality-engine/tree/696115f0a60c3f1bb3e2b3d27bfd6d127ffe66ca/execution/_Decomposition) | “Accept Group 1 at 696115f and proceed to Group 2” — Basis, normalized scope, vocabulary, objectives and structure signals accepted for structural proposals. |
| 2 | [`3458a52784dd2eacb5c8925936a61f4821116d21`](https://github.com/sgttomas/chirality-engine/tree/3458a52784dd2eacb5c8925936a61f4821116d21/execution/_Decomposition) | “Accept Group 2 at 3458a52 and proceed to the Group 3 audit” — Nine Packages, eight comparisons, structure by reference, order, examinations and setup transition accepted for independent audit. |

**Group 3 remains open.** The owner may accept the audited package as
the basis for downstream use or return affected parts for repair. The
audit record belongs on the PR. Final acceptance and integration must
precede handoff. Neither earlier decision authorizes setup, trials,
implementation, release, a particular connector or additional authority.

- [Packages and Deliverables](#packages) · [Structure](#product-structure) · [Allocation and order](#allocation)
- [Examinations and first working exchange](#examination-and-integrated-path) · [Coverage](#coverage--telemetry) · [Open choices](#open-issues)
- [Accepted basis](#basis-and-provenance) · [Previous numbered sections](#v050-reference)

## Packages

The first seven domains retain their existing accountabilities. The new
split follows two questions that can vary independently. What work did
the person mean, and what may happen to it? A reference can survive a
handoff without conveying any right to operate.

| PackageID | Name | Scope and inclusion | Exclusion |
|---|---|---|---|
| PKG-01 | Verification Gate & Boundary Enforcement | Existing boundary, size and verification conditions | No new gate or release work |
| PKG-02 | Engine Core & Orchestration | Typed host API, projects, threads, workflows, events, assignment and assembly | Supplier wire and domain meaning |
| PKG-03 | Harness Supply & Verified Launch | Installation, versions, platform seams, executable identity and process lifetime | In-session policy |
| PKG-04 | Harness Adapters & Test Fidelity | Supplier offers, access ceilings, capability evidence and replacement comparisons against actual suppliers | Live document availability |
| PKG-05 | MCP Tool Plane | Bridge attribution and limits, leases, restricted catalogs and direct server separation | Authorization and execution of domain work |
| PKG-06 | Contained Sessions | IF-14 and its bounds, observed activity, host choices and refusals | New standard-session interactions |
| PKG-07 | Desktop Kit | Optional IPC, composable views, public state, installation and conversation controls | Application-specific layout and operation semantics |
| PKG-08 | Shared attention and continuity | Pair a conversation with indicated work, admit an incoming question and revisit the basis of a result | Permission to act, durable evidence storage |
| PKG-09 | Application operations and controls | Reuse an operation across hosts and callers, compare routes, check conditions and inspect effects | Bridge admission, supplier selection and the program's domain rules |

## Deliverables

[Deliverables.csv](Deliverables.csv) gives the full records grouped by
Package. The 26 existing rows carry earlier artifacts and original sizes.
Their historical descriptions and phases refer to work already integrated,
including #90–97 and the later gate work through #106. A mapping on those
rows identifies where to look for preservation evidence. It does not
backdate a requirement into a local contract, certify a criterion or
commission a rebuild. The four L contexts belonged to that earlier work.

The eight new `TEST_SUITE` Deliverables below describe executable Rust
reference uses. A host example must use public Engine surfaces for the
exchange. The enclosing test may drive a scripted supplier, inspect a
recording or observe calls independently. Keep the two roles distinguishable
so a test-only facility never masquerades as a reusable public feature.

| DeliverableID | Intended result | Required input and use | Size |
|---|---|---|---|
| DEL-04-06 | Compare a real interaction difference across harnesses, checking what a host can discover before attempting it. | Snapshot declarations and Tested Version recordings of a supported and an unsupported action. Use fork as the existing contrast, without claiming new supplier support. | S |
| DEL-08-01 | Reopen a separate result with another harness and distinguish observed inputs from current files. | Public workflow choice and message path (REQ-013), two saved inputs and independently kept owner evidence. Vary the file at the same path and withhold a source. | M |
| DEL-08-02 | Send a question from a chosen conversation about indicated work and point back to the same work after focus changes. | Two conversations, a local owner with distinguishable views, a fixed indication and an explicit follow choice. Use public send and a host tool under a real bridge lease. No incoming route needed. | M |
| DEL-08-03 | Admit a simulated incoming question to just the intended host and thread, or withhold it. | Reuse DEL-08-02's round trip with two host instances. Supply source, caller, grants, closure and withdrawal as test inputs. Real caller verification is open under OQ-010. | M |
| DEL-09-01 | Reuse one local connection in two host contexts and substitute one read without widening any grant. | DEL-08-02's owner and indication give an independent target. DEL-04-06 distinguishes observed supplier offers from test substitutes. Keep the second read local where no equivalent supplier action exists. | M |
| DEL-09-02 | Exercise a conditional change through a leased tool and compare actual owner effects with the reported outcome. | DEL-09-01's connection and access cases. Supply an owner with independently changing draft and rule inputs and an option to enforce conditions at application. | M |
| DEL-09-03 | Interrupt a call and recover its actual outcome without reviving a turn. | DEL-09-02's identified operation, independent owner observation and a controllable gap between admission and reply. Compare a new human action with a request in a fresh turn. | M |
| DEL-09-04 | Exercise one operation through conversation, an instrument and a custom control. | DEL-09-02's owner rule and actual effect. Provide host-selected caller contexts for each route. Model authorship as data. The host chooses what may execute. | M |

The case author owns the result and its examination. People are unassigned.
Cases produce local observations and a comparison of what Engine supplied,
what the host supplied and what remains unknown. Reproducing a missing
guarantee can complete a comparison. It leaves that product outcome unmet.
A simulated owner, supplier or control cannot establish the corresponding
real program's behavior. No case grants authority or requires a named
application, connector, supplier upgrade or authenticated account.

## Product Structure

**Existing structure carried by reference.** Inherit [the ratified live
tables](https://github.com/sgttomas/chirality-engine/blob/d55b5d3b51d7e2e381c4edc24d0d4b0011f95837/execution/PRODUCT_STRUCTURE.md)
§§1–2, including locations, stewards, high-consequence classifications,
all contract fields and existing checks. The cases use the existing product
without changing it. Reference cases are neither a second
product implementation nor a new dependency of the core.

The one-way dependency order remains MOD-06, MOD-01, MOD-02, MOD-07,
MOD-09, MOD-08, MOD-10, MOD-04, MOD-05. Only MOD-06 is external. Only
MOD-05 has high consequence marked no, subject to Interface and effect
routing. There are no current departures or staged second implementations.
The numbered reference below describes an earlier transition.

## Interface Register

Inherit each provider, `DefinedBy`, `MustHold` and change rule in live §2.
The eight cases use these Interfaces unchanged.

- The typed Message selects a workflow by ID. Neither the ID nor a
  prior inspection proves the text used. The public thread reference
  does not identify live work. Keep the owning program's evidence and
  conversation association in the reference host (IF-03, IF-17).
- An adapter declares supported actions through IF-13. A connection can
  disappear while a catalog is still visible. A handler must test its
  present availability and authority at use. The bridge supplies caller
  context, without validating domain semantics (IF-03, IF-10).
- A tool invocation ID need not identify an operation in the owning
  program. The handler future can be dropped before the caller learns
  what happened. Retain the effect and cancellation decision with that
  owner. A binary tool success value alone cannot establish the effect.
- Apply the REQ-009 restricted-launch exception to IF-06 as defined in
  [the assignment contract](../../docs/assignment.md#the-tools).
  The live description discrepancy remains visible below. IF-04 and IF-14
  stay intact. No test host defines a wire format or shared stored form.

## Allocation

- **DEL-02-06** — After the eight comparisons, one owner integrates the core
  and standard adapters with the generated client and IPC boundary in
  [the new allocation](../PRODUCT_STRUCTURE.md#6-conditional-turn-admission).
  Host examples exercise the assembled Engine without moving into the product.

### Earlier allocation

The following allocation covers the comparisons. Earlier landings,
cross-Package examinations, contention treatments and the completed
coupled core are preserved in [the existing allocation](../PRODUCT_STRUCTURE.md#3-allocation)
and numbered §13 below. Each existing row has **no new landing**.

| DeliverableID | Product landing | Authored test material |
|---|---|---|
| DEL-01-01, DEL-01-02, DEL-01-03, DEL-01-04 | none | Earlier gate work only |
| DEL-02-01, DEL-02-02, DEL-02-03, DEL-02-04, DEL-02-05 | none | Existing core and assembly |
| DEL-03-01, DEL-03-02, DEL-03-03, DEL-03-04 | none | Existing supply and launch |
| DEL-04-01, DEL-04-02, DEL-04-03, DEL-04-04, DEL-04-05 | none | Existing adapters and replay |
| DEL-05-01, DEL-05-02, DEL-05-03 | none | Existing tool plane |
| DEL-06-01, DEL-06-02 | none | Existing contained modes |
| DEL-07-01, DEL-07-02, DEL-07-03 | none | Existing desktop kit |
| DEL-04-06 | none | Capability comparison |
| DEL-08-01 | none | Saved inputs, changed source and clean receiving context |
| DEL-08-02 | none | Local work owner, paired exchange and isolated test driver |
| DEL-08-03 | none | Source and destination admission cases |
| DEL-09-01 | none | Two read routes and a separately withdrawable indication |
| DEL-09-02 | none | Owner action, controlled mutation and effect observation |
| DEL-09-03 | none | Cancellation, late action and uncertain outcome |
| DEL-09-04 | none | Independent caller and control entry cases |

### Order and shared work

Use the established test-only area `crates/engine/src/testkit` (live §1,
outside the product partition). The existing scripted transport can drive
an assembled Engine. Use unchanged recordings to check real differences
separately. A new recording requires its own authorized capture.
No generated file, manifest, release data,
activation check or shared product source is an output.

7. DEL-04-06, DEL-08-01 and DEL-08-02 can start independently on the
   current product. DEL-08-02 alone shows the first exchange. No dependency on saved-result handoff or an inbound sender.
8. DEL-08-03 follows DEL-08-02. DEL-09-01 follows DEL-08-02 and DEL-04-06.
9. DEL-09-02 follows DEL-09-01.
10. DEL-09-03 and DEL-09-04 each follow DEL-09-02 and can proceed separately.

Phases 0–6 retain the historical hints for the 26 existing rows and
their needs. Phases 7–10 describe when an examination can be prepared
on the inputs above. They impose no preparation barrier between unrelated cases.
Keep each addition in its own test files. Only registration in
`testkit/mod.rs` requires a shared edit.

- Registration order: DEL-08-02 > DEL-04-06 > DEL-08-01 > DEL-08-03 > DEL-09-01 > DEL-09-02 > DEL-09-03 > DEL-09-04

This serializes the shared edit and integration. Each author takes the
previous registration, adds their own and checks that earlier cases are
still discovered. Independent preparation can overlap. The integration
owner coordinates each handoff. Reuse earlier helpers by reading them.
When another case needs a changed helper, its author coordinates with
the earlier author and reruns the earlier cases plus their dependents.
The integration owner checks all cases together after the last addition.
Existing captured frames are read-only. Local work samples are synthetic,
case-owned and independent of recordings. No contention in product Modules.

## Examination and Integrated Path

- **DEL-02-06** — Compare two independent senders while one start awaits
  acknowledgement. Include a busy turn discovered during resume. Check the
  supplier input, waiting list and returned turn through settlement.
  Require an explicit new submission after refusal. Repeat the accepted
  path on all three adapters (OBJ-004).
  Follow the typed call through Tauri to the observed turn (OBJ-010).
  Use two host examples with different work and withdrawal rules to check
  the target and late replies (OBJ-011). Keep the ordinary send runs.

### Earlier examinations

Each row names a repeatable check. “Yes” means an inexpensive local
examination exists, even where the final claim also needs live evidence.
For preserved rows the original local criteria remain in force. The table
identifies evidence for the current meanings, including conditions split
out at Group 1.

| DeliverableID | Observe | Cheap |
|---|---|---|
| DEL-01-01 | Boundary and router fixtures distinguish violations and review routes. | Yes |
| DEL-01-02 | Check warrants, route selection, thin path output and failing-main disarm fixtures. | Yes |
| DEL-01-03 | Each named gate attack trips the expected check. | Yes |
| DEL-01-04 | Native metadata rejects dependency departures and distinguishes 600 from 601 lines. Inspect whether each boundary still hides one responsibility. | Yes |
| DEL-02-01 | Core has no adapter dependency. Replay numbered reads including overlaps, workflow discovery and selection, questions and approvals. | Yes |
| DEL-02-02 | Restart preserves the chosen harness and saved settings without Claude Full access, transcripts or queue persistence. Check workflow paths separately from content. | Yes |
| DEL-02-03 | Unsupported action reaches no supplier. Waiting messages reappear in order from Engine state. | Yes |
| DEL-02-04 | Observe eight assignment pairs, refusals, messaging, thread listing and reading, report and close within the access ceiling. | Yes |
| DEL-02-05 | Compile a Rust consumer, verify generated bindings and check public operation parity without desktop dependencies in the core. | Yes |
| DEL-03-01 | Check reported versions and refusal of below-minimum versions in all transitions. | Yes |
| DEL-03-02 | Exercise local supply fixtures through cancellation, failed update, running leases, rollback, pending restart and unmanaged path. | Yes |
| DEL-03-03 | Identity substitution fails. The supervisor handles exit and shutdown before reap where supported. | Yes |
| DEL-03-04 | Exercise the supported wrapper and denied decoy against IF-01 on the primary platform. | Yes |
| DEL-04-01 | Compare Codex protocol and recording versions with the Tested Version. | Yes |
| DEL-04-02 | Replay real frames for each harness and compare Engine-produced interface fixtures, including failure and restart. Actual supplier and sign-in evidence stay separate. | Yes |
| DEL-04-03 | Replay shared Codex startup, history overlap, interruption of one turn and survival of the shared process. | Yes |
| DEL-04-04 | Observe grant subset or refusal before start, including the confirmed Claude turn and absence of a durable Full grant. | Yes |
| DEL-04-05 | Observe capability-dependent forks, child visibility and Stop, including the parent-only Antigravity case. | Yes |
| DEL-05-01 | Exercise discovery, bearer handling, bounds, raw arguments, repeated IDs, caller attribution, withdrawal and loss of the reply. | Yes |
| DEL-05-02 | Compare MCP registration, application and restricted catalogs, native subagent calls and per-tool approvals. | Yes |
| DEL-05-03 | Check direct routes, no unsolicited header, refusal before callback and startup, Codex header lifetime and independent agent selection. | Yes |
| DEL-06-01 | Exercise Codex catalog, refusal, supplier request, fixed reservations and bound through close with one readable cause. | Yes |
| DEL-06-02 | Repeat on native recordings, checking actual offers against allowed calls. Keep outstanding live registration evidence distinct. | Yes |
| DEL-07-01 | Compare generated command, ACL and client lists and run the marked IPC thin path. | Yes |
| DEL-07-02 | Use Engine data to exercise first use, sign-in controls, recovery and restart for each harness. Owner sign-in remains separate. | Yes |
| DEL-07-03 | Compose independent views and CSS-free state in a consumer. Observe available actions, diffs and event recovery. | Yes |
| DEL-04-06 | Compare fork outcomes at a specified message against declarations and supplier frames. Record retained context and qualifications, refusal without dispatch and unrelated actions still available. | Yes |
| DEL-08-01 | Inspect both saved inputs, originals unchanged and separate result. Replace instructions between inspection and send and again before reopening. Attribute only what independent observations support. Reopen with a different harness, no prior conversation, one unavailable source and fresh access checks. | Yes |
| DEL-08-02 | Indicate different work twice in one conversation before the first response. Change focus and draft values. Check each return against its original objects. Compare fixed rows with an explicitly reapplied filter of equal count but different identities. Expire each reference in turn and require reselection. Reject a zero-row false match. | Yes |
| DEL-08-03 | With two hosts and colliding local names, verify no source disclosure before choice. Follow the selected host and work through both delivery and return. Deny a stale association, a closed host, an unauthorized caller and a revoked source without a delivery or turn. | Yes |
| DEL-09-01 | Compare objects, coverage, draft values and recovery on both reads. In each host try a forbidden write against the same target before and after substitution. Observe refusal and unchanged owner state. Disconnect highlighting, invoke the stale entry, deny an out-of-grant object and compare listing with admission on reopening. | Yes |
| DEL-09-02 | Admit only a matching operation. Change just the rules between read and write, then revoke access. Check all-or-nothing refusal, a separate proposal or copy where write-time protection is absent, and unchanged source after decline. Distinguish attempted, applied, refused and lost confirmation. | Yes |
| DEL-09-03 | Stop the turn after admission. Observe late calls refused, admitted work still identifiable, targeted cancellation leaving a concurrent operation alone and independent inspection before retry. Exercise lost confirmation both with and without effect. Recheck authority and inputs on later consent by either route. | Yes |
| DEL-09-04 | Compare affected objects, qualifications and actual outcomes on three entries. Observe the human caller and current host grant without a turn lease, versus the leased agent call. Deny the same forbidden edit after narrowing access, including rerunning a saved control. Identify a missing calculation rather than synthesizing authority. | Yes |

**Thin end-to-end path.** DEL-08-02 carries the first exchange. In one
standard host choose an existing idle thread and a fixed indication.
The example host gives each indication a distinct local reference bound
to host instance, project, thread and the owner's work reference. Send the
question with that reference through `Engine::send`. A scripted supplier
returns it in a tool call through Engine's leased bridge. Check the host
binding and actual caller context before resolving the work under current
authority. Return what was read and point back to those same objects in
the owning view. Compare destination events and owner state independently.

Keep that association in subsequent cases. A successful send can mean
steering or queueing and returns no turn ID. Never use a mutable current
selection per thread. Exercise a second indication before the first reply
and reject a mismatched host or expired reference. The reference grants
nothing. The test host supplies the association. An opaque reference in the
existing message text requires no new message field. Do not send a
grant, persist a new record or assume a live supplier can use it.

**Substitution before writes.** DEL-09-01 supplies its own synthetic
forbidden-write attempt and checks that the owner was untouched. It needs
no conditional writer from DEL-09-02. Observe the listing separately from
the handler’s refusal, both before and after reopening. The
[catalog](../../crates/mcp/src/catalog.rs) is encoded at endpoint startup.
[Codex](../../crates/adapters/src/codex/plane.rs) shares an endpoint across
threads. [Native sessions](../../crates/adapters/src/harness/start.rs)
can start new endpoints with the same configuration. Reopening need not
remove a stale entry. If a revised catalog is compared, record the new
Engine configuration and its cost as host work. OQ-007 stays open.
Document any still reachable independent write path before judging
equivalence.

**Integration.** The desktop path via EngineClient and Tauri remains a
separate regression check. No new coupled core is needed. Each later case has
a usable predecessor and its own observation.

### Objective checks and carriers

| ObjectiveID | Comparison | Carrier |
|---|---|---|
| OBJ-001, OBJ-002, OBJ-003 | Existing pilot only. Check partition, proportional route, warrants and failure under attacks. | DEL-01-01, DEL-01-02, DEL-01-03 respectively |
| OBJ-004 | Match actual supplier offers, refusals, queue behavior and availability after partial substitution. Check what the alternative cannot replace. | DEL-04-06 with DEL-09-01 and core replay |
| OBJ-005 | Compare each isolated first-use, update and recovery path with the verified installation and restart. | DEL-07-02 with PKG-03, owner for sign-in |
| OBJ-006 | Exercise the separate domain consumer and each harness. Compare discovery, routed calls, post-Stop refusal and independent owner custody. | DEL-05-02 with DEL-05-01, DEL-05-03 and DEL-07-03 |
| OBJ-007 | Compare bounds, causes after close and revocation for each catalog-only session, including supplier requests. | DEL-06-01 and DEL-06-02 |
| OBJ-008 | Inspect instructions at send, the person's actual answers, diffs, supported forks, assignment pairs, reports and ceiling refusals. | DEL-02-04 with DEL-04-05 and DEL-07-03 |
| OBJ-009 | Match Tested Version observations to replay and Engine data to interface tests. Account separately for unavailable live checks. | DEL-04-02 |
| OBJ-010 | Build the independent consumer at one revision and compare generated operations, state exports and boundary checks. | DEL-07-01 with DEL-07-03 and DEL-01-04 |
| OBJ-011 | Follow one authorized exchange through changed focus. Check loss of either reference and absence of premature disclosure. | DEL-08-03 with DEL-08-02 |
| OBJ-012 | Compare owner effects before and after interruption with reported outcomes, including independent control and recovery limits. | DEL-09-03 with DEL-09-01, DEL-09-02 and DEL-09-04 |
| OBJ-013 | Check the same permitted and forbidden actions across each control with no authority gained by composition. | DEL-09-04 |
| OBJ-014 | Compare original observations with changed and unavailable sources on handoff under fresh grants. | DEL-08-01 |

## Coverage & Telemetry

Group 3 candidate, 2026-12-13. The registers are unchanged from the
accepted Group 2 commit. The PR identifies the exact audit revision.

| Population | IN | OUT | TBD | Scope items | Objectives | Deliverables |
|---|---:|---:|---:|---:|---:|---:|
| Group 1 basis | 107 | 16 | 12 | 135 | 11 | 23 existing and 8 new |
| Prior identities only | 12 | 2 | 0 | 14 | 3 | Existing rows only |
| Combined registers | 119 | 18 | 12 | 149 | 14 | 34 distinct |

Of the 107 current IN items, 85 preserve requirements and 22 guide the
comparisons. A mapping identifies accountability without claiming delivery.

| Check | Current result |
|---|---|
| Flat Packages and coverage | 9 Packages. 0 unassigned or multiply assigned items, 0 IN items without work mappings, 0 OUT or TBD production links and 0 unmapped objectives. |
| Context Budget QA | New work has 1 S, 7 M, 0 L, 0 XL. Combined totals are 3 S, 27 M, 4 L, 0 XL. No size exception. |
| Product Structure and Interface Register | 9 live Modules and 15 Interfaces by reference. Every Module has one steward. Every Interface has one definer. No unbuilt Module needs a builder. |
| Contention | 0 contended Modules for the new work, 0 untreated. One shared test registration across 8 Deliverables in 3 Packages, serialized in [Allocation](#allocation). No new coupled core. |
| Open issues | 4 contained choices and 8 direction items, 2 evidence limits, 1 description discrepancy and 1 setup transition, identified below. |

## Open Issues

- **Contained choices (4).** SOW-063 through SOW-065 and SOW-131
  retain DEL-06-01 TBD-001 through TBD-004 without a landing. No proposal
  changes host isolation, traffic inspection or proof of launch.
- **Direction (8).** OQ-006 through OQ-012 correspond to SOW-132
  through SOW-139. OQ-008 separates host execution from reusable support.
  [The ledger](ScopeLedger.csv) carries the owner and trigger for each.
  The [comparisons below](#what-would-resolve-the-open-product-choices)
  supply evidence, never those decisions.
- **Qualification (OBJ-005, OBJ-007, OBJ-009).** Preserve the v0.5.0 limits below. Local replay
  cannot establish authenticated use, live registration or downstream
  adoption. The continuing scenarios still require their own evidence.
- **External validity (OQ-006 through OQ-012).** An actual program's selection identity,
  caller verification, conditional write, cancellation, inspection and
  withdrawal behavior are unknown. No actual program, supplier-native
  selection, channel or protected operation is assumed. Before offering
  one, compare it with the controlled cases under the relevant OQ. If
  support requires a new public contract, present the actual consumer
  gap, candidate provider and effects for a separate structural decision.
- **IF-06 and MOD-10.** Carry the [restricted catalog discrepancy](#identity-and-continuity)
  for a separate factual correction. No relaxation of REQ-009.

### Setup transition for the owner

**Group 2 retains the added traceability and all existing commitments.**
The Library setup comparison reads the 26 existing
scopes and needs files. It reports zero errors and 86 XSU-003 warnings
across 20 scopes. Their frontmatter omits 78 scope links and eight
objective links now present on the preservation rows. These are exactly
the additional links relative to the Group 1 registers. Every earlier
local reference still resolves. A link identifies evidence to inspect.
It cannot add a criterion to completed work or establish that it passed.

All 94 comparable existing Deliverable needs retain their phase checks.
The one registration chain is readable. None of its seven adjacent pairs
can be checked against needs until the eight new localities exist.
The existing DEL-02-01 and DEL-04-03 cycle and 19 unknown inputs are
unchanged. No new work relies on resolving these through a phase number.

If setup is later authorized, compare the additional links with each
local scope and its current evidence. Reconcile factual traceability
where warranted. Surface any change of obligation or criterion to the
owner. Author new needs from the functional inputs above and the distinct
registration handoffs, then check the chain and phase comparisons again.
Do not treat this transition as completed setup.

### Outside assumptions

The work order relies on existing local replay and a controllable
supplier substitute. No new OS support is assumed. During preparation the offline
conformance and pair replays, restricted-offer test, queue recovery,
workflow discovery, direct-server restriction, bridge cancellation and
handler-drop tests, and a recorded request to a contained client passed.
They support reusing the seams. They do not prove a new interaction.
`testkit/fake.rs` and `tool_plane.rs` drive a scripted supplier and actual
leased endpoint. `testkit/conformance/scenario.rs` describes calls of
Engine's own tools. It cannot by itself prove application effects.
Recorded replies constrain replay, so vary owner effects in the scripted
driver without rewriting recordings. No unobserved external behavior is
needed for these test-only cases.

If a comparison exposes a shortfall, identify the missing guarantee
before selecting a product extension. Keep the existing route where
it serves equally well.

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
- `execution/_Decomposition/DECOMPOSITION.md` is the working surface.
  [ScopeLedger.csv](ScopeLedger.csv) is the structured scope of work
  and gives each home, source and mapping. [Deliverables.csv](Deliverables.csv)
  holds the work, artifacts, responsibilities, context and order hints.
  [ContextBudgetQA.csv](ContextBudgetQA.csv) records size, risk and treatment.
  All three are authoritative companion registers for this candidate.
  The [Group 1 registers](https://github.com/sgttomas/chirality-engine/tree/696115f0a60c3f1bb3e2b3d27bfd6d127ffe66ca/execution/_Decomposition)
  remain the exact lookup for existing local scopes and the numbered
  sections below. The additional links leave those contracts intact.
- Current code, [product structure](../PRODUCT_STRUCTURE.md), local contracts,
  gate and §8 references inform feasibility and interpretation only. This
  includes the [embedding example](../../README.md#using-the-parts-in-an-application),
  [supplier](../../docs/harnesses.md), [assignment](../../docs/assignment.md)
  and [containment](../../docs/embedding.md) accounts and
  [T3 patterns](../../docs/t3code-patterns.md). External design precedents
  in §8 supply no requirements or evidence of adoption.

## Vocabulary Map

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

## Scope Ledger

[ScopeLedger.csv](ScopeLedger.csv) contains the structured scope of work
(SSOW). It reproduces the accepted 135 statements, classifications,
PRD references and objective mappings. Goals are in §1, scenarios in
§5 and OQs in §9. Additional rows flagged as prior accountability only
retain their original basis. Only IN rows map to work. SOW-105 through
SOW-126 express standard-session direction. The three experiments remain
exploratory. A Package home records accountability even for an exclusion
or unresolved choice.

## Objectives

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

## Continuity and unresolved choices

### Identity and continuity

The previous ledger has 67 distinct IDs, with SOW-066 and SOW-067 between
SOW-032 and SOW-033. Preserve all of them and OBJ-001 through OBJ-010.
The following dispositions distinguish existing accountability from the
product basis for this candidate.

| Prior references | Treatment |
|---|---|
| SOW-001–SOW-008, OBJ-001–OBJ-003 | Preserve completed pilot identities and exclusions under PS §3. Recent gate changes are supporting conditions only. |
| SOW-009–SOW-031, SOW-033–SOW-035, SOW-037–SOW-046, SOW-049, SOW-051–SOW-066, OBJ-004–OBJ-010 | Retain the corresponding subjects above at current PRD limits. The Group 1 registers preserve original source mappings. One-time migrations such as removal of Codex dynamic tools and the separate embedded engine have already occurred. |
| SOW-032, SOW-036, SOW-067 | Preserve native subagent tool inheritance, nested assignment attribution and per-tool approval commitments in DEL-05-02 and DEL-02-04. #47 explicitly made SOW-067 IN. The new PRD does not independently specify these mechanisms. Keep their existing checks without inferring new grants or recasting them as new product work. |
| SOW-047, SOW-048 | Single IPC declaration and native build boundaries remain established means under DEL-07-01 and DEL-01-04. Preserve the contracts without deriving fresh gate work from Goals 3 and 5. |
| SOW-050 | Historical exclusion of Windows and Linux qualification for v0.5.0. §6 retains platform seams under SOW-049 and sets no new qualification date. |

**Current basis.** Earlier summaries of saved settings,
all-pair assignment and fixed memory (SOW-011, SOW-033, SOW-038) yield to
REQ-002, REQ-015 and REQ-017 for this candidate. The [assignment scope](../PKG-02/DEL-02-04/ScopeOfWork.md)
AC-001 already distinguishes eight successes from refusals. Keep the fixed
reservations and total bound of IF-14. SOW-097 describes the PRD floor.
DEL-06-01 AC-001 and VER-001 retain their startup reservation and growth
checks even below the aggregate bound. The retained-bearer constraint in
SOW-066 spans bridge revocation and the direct-header restrictions now
separated in SOW-090–SOW-091. The release-era deferral in §7 describes timing.
[DEL-01-04](../PKG-01/DEL-01-04/ScopeOfWork.md) and #104 now enforce 600 lines
for covered sources. None of these readings retires an existing criterion.

**Description needing correction.** PS §1 MOD-10, §2 IF-06 and the
[assembly comment](../../crates/engine/src/lib.rs#L115) describe Engine
orchestration as reaching every standard session. REQ-009 excludes orchestration under Claude Code's
restricted application catalog. [Session startup](../../crates/adapters/src/harness/start.rs)
selects application tools alone and the [offer test](../../crates/engine/src/testkit/restricted_offer.rs)
distinguishes both policies. Propose qualifying all three descriptions to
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
