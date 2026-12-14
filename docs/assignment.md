# Assignment between threads (`IF-06`)

This technical contract defines `IF-06`: the engine's tools `assign`,
`message`, `threads`, `read` and `close`, in the namespace `chirality`, on
every harness. The core provides them (`crates/core/src/assignment`, `MOD-02`).
[`PRD.md`](PRD.md) states the product requirement (REQ-015).

A supplier's subagents are the agent's own helpers: they run inside its turn,
and the person can watch and stop them. Assignment is the other relation T3
Code has: one thread gives work to another, ordinary thread; the two exchange
messages; the person can open, talk to and direct either. No supplier offers it
across harnesses, so the engine provides it, with tools of its own given to the
agent as an application's are.

## The tools

By default, standard sessions on all three harnesses offer `chirality`
as its own MCP server beside the application's namespaces on the tool
plane (`IF-10`). Engine omits this namespace in contained sessions and
on a [restricted Claude Code launch](harnesses.md#application-tools)
(`ToolPolicy::ApplicationCatalog`). Both `EngineConfig::tools` and the
bridge reject application catalogs that name the reserved `chirality` namespace.

- `assign`: start a new thread, on this thread's harness or another
  (`harness`: `codex`, `claudeCode` or `antigravity`), in this thread's project
  or another the person has added, with a title and a brief, optionally a
  workflow picked into the brief, a model, a reasoning effort and an access
  level. On its own harness the new thread takes the assigner's selections
  unless the call names others; on another harness, that harness's own (its
  default model) unless named. The title is the new thread's title on every
  harness; the brief is its first message, never its title. Returns the new
  thread's id, harness, project and the access it started at, as its harness's
  adapter knows it (`unknown` where it knows none, as on Antigravity).
- `message`: send text to another thread, by id, to start or continue an
  exchange; not to the caller itself, nor to a subagent, which takes its
  messages from the agent that started it.
- `threads`: the threads the agent can address, on every harness and in every
  project, most recently active first, each with its title, harness, project,
  whether it is running, idle, failed or waiting on the person, and its
  relation to this one (it assigned it, it was assigned by it, or none); and
  the projects, by name and path.
- `read`: another thread (any the person has, in any project, a subagent's
  too; not the caller's own), starting no turn there and queuing nothing (a
  Claude Code or Antigravity thread with no session open may have its supplier
  started to read its history), from
  its supplier's history, read newest first a page at a time (Codex's
  `thread/turns/list`, a few turns to a page) only as far as the answer needs:
  its title, project, status and last error (the one the engine saw, or else
  the latest turn's), then its items newest first. A thread its supplier has
  not kept yet has its header and no items. `view: messages` (the default)
  gives the person's messages, messages and reports from other threads with
  their sender, a completed turn's final reply (its last message that its
  supplier does not call commentary) and, for a turn with none (running,
  stopped or failed), its latest message marked as an update with how that turn
  stands and its phase where the supplier gives one; `view: activity` adds the
  work: commands, file changes and tool calls, each named, with its status
  where the supplier gives one (Codex: in progress, completed, failed or
  declined) and output cut short. Every text, the header's too, is cut to a
  size, a file change lists a few of its files, and the whole answer is kept to
  about 16 KB: the first item is cut further until it fits (or is said to be
  too large), so every answer shows something or ends. When there are more,
  the answer gives `before`, naming the supplier's page, the turn and the item
  it stopped at, which goes on from there however many turns have come since
  (a supplier's page too long to give back is left out, and the turn is found
  from the newest; the pages read to find it do not count against the pages one
  read looks through, so each answer with more goes further, though it may
  show nothing, and a turn far back is read up to, however many pages of the
  thread's history that takes); a `before` that is not one a read gave, or whose turn is
  gone, is refused; `limit` bounds the items.
- `close`: end an assignment this thread made; no more reports come from it.

A call is answered once its work is done (a thread started, a message started
or queued); it does not wait for the turn it starts, which may end first.

**Approval.** Each of the five tools is pre-approved (the owner's decision,
`DEL-02-04/TBD-001`). Codex runs it with no prompt (`approval_mode` per tool in
the thread's `mcp_servers`); Claude Code runs it with no prompt
(`--allowedTools`). Antigravity has no per-tool pre-approval at its Tested
Version: in the preset the engine's recordings run it with, it asks the person
before each call (a preset the person chooses may not), and the engine never
answers for them.

**Subagents.** A subagent has its parent's tools, these too. Where its supplier
names it on the call (Codex, `_meta.threadId`), every call of these is refused:
a subagent takes no message, so it could hear no report, and it starts no
thread. Where its supplier does not (Claude Code, Antigravity), the call is its
parent thread's, as every call on that session is.

## What happens

- **The mark.** A brief, message or report is a message whose text begins
  with `<thread-message from="<thread id>" title="<title>"/>` (with
  `report="completed|stopped|failed"` on a report) and a line break, then the
  text, on every harness. The engine reads it back from each supplier's history
  and events into the message's sender (`from`) and its own text; the
  interface shows the message as from that thread, not from the person. A
  message the person writes that begins with a mark is shown as from that
  thread.
- **Who assigned whom.** `assign` records the new thread's assigner in the
  routing index, and the snapshot shows it (`assignedBy`); the threads a thread
  assigned are those that name it there. A fork is not an assignment. A Codex
  thread assigned before the index kept assignments is recognised by its first
  message, marked as from its assigner, and held in memory: before its first
  report, its assigner's history is read for a completed `close` of it, and
  the assignment is recorded then, closed (nothing is reported) or not; so is
  it when its assigner closes it. After a restart before then, it is
  recognised again.
- **Delivery.** A `message`, and a report, go through the turn-delivery queue:
  to an idle thread at once, starting a turn; to a running one once the engine
  has seen that turn end, never steering it, after what waits there before it.
  Messages to a thread arrive in order, each starting a turn of its own. A
  delivered turn runs with the receiving thread's own settings as they are when
  it starts, read only where its access is not known (on Codex, no higher than
  Codex resumed the thread with). A thread whose running turn the engine found
  in its history, or whose person's message is starting a turn, takes a
  message to wait. A `message` its supplier refuses at once fails the call; a
  delivery refused after waiting, and a report, is told on the receiving
  thread, and is not sent again. A delivery whose supplier stopped as it was
  sent holds its thread until the supplier is back (two minutes at most) and
  its history says whether it arrived: where a turn after the last one known
  opened with it, it is not sent again; otherwise it is sent then, once; past
  that, it is told as not delivered. What waits is held in memory only: a
  delivery waiting when the engine stops is not made.
- **Reports.** When a turn that another thread's message started (a brief, or
  any `message`, whether or not that thread assigned this one) ends, its last
  reply goes back to that thread, marked as a report with how the turn ended. A
  turn of an assigned thread whose first message is marked as from its
  assigner reports to it too when the engine did not see it start (as after a
  restart), whoever sent that message: a person's message carrying the
  assigner's mark counts as the assigner's. A report's own turn reports
  nothing, so exchanges cannot go on by themselves; other turns the person
  starts report nothing. Reports to one thread are delivered in the order the
  engine saw their turns end, each waiting for the turns before it there,
  except the turn of a brief that ends before its assignment is recorded,
  which takes its place when it is looked at. Looking at an ended turn for its
  report, including waiting for an assignment still being made, has a deadline
  of 30 seconds; a report owed by a turn another thread's message started that
  cannot be made (the read failed or took longer, or the turn is not in the
  history) is said in that turn as an error item, and neither the turn nor the
  thread changes. A report found only from a turn's mark that cannot be made
  says nothing.
- **Close and archive.** `close` records the assignment closed in the routing
  index: reports waiting from that thread are dropped, and no more are made,
  across restarts. Archiving either thread drops what waits from or for it.
- **Approvals and questions** in an assigned thread go to the person on that
  thread, as on any thread. Its assigner is not told; it hears when the turn
  ends.

## Access

An assigned thread never starts above its assigner's access. The assigner's
adapter supplies the ceiling for the call through `assignment_ceiling` (`IF-13`).
The target adapter's `open_assigned` keeps the requested level if it fits,
otherwise choosing the highest level it can establish is within the ceiling.
An unknown ceiling permits at most read only. If no level is demonstrably
within the ceiling, the assignment is refused before a thread starts.
At their Tested Versions:

- Codex starts at read only, workspace write or full access, whichever is
  within the ceiling, and runs its first turn only once Codex reports it
  started within it. Every later turn of the thread keeps the same bounded
  grants.
- An assigned Claude Code thread starts at most in `acceptEdits`. A person
  can choose Full access for an assigning Claude Code turn in a standard
  session. The adapter verifies the grant on that command and its live tool
  lease before opening a worker and again before sending the brief.
  The assignment grant ends with the turn. Claude Code's own permission
  mode can stay selected in the running session. The standard composer
  sends its current selections with the person's next message. A message
  or report from another thread cannot carry that choice forward.
- Antigravity has no mode known to stay within a ceiling below full access, so
  an assignment to it from a thread below full access is refused.

A higher level is reached only through the harness's own permission request,
answered by the person.

## What the person sees

Assigned threads are ordinary threads, at the same level in the list. Each
shows which thread assigned it; the assigner's conversation shows each
`assign`, `message`, `threads`, `read` and `close` call as an item, naming the
other thread once it is known. The person can open, send to and stop either,
at any time.

## What the engine keeps

Beyond its routing index of every thread (`DEL-02-02`), the engine keeps, per
thread, only the thread that assigned it (`assignedBy`), the title the
assignment gave it, and whether that assignment is closed (`closed`), in
`routing.json` in its state folder. Briefs,
messages and reports are messages in each supplier's history, marked with
their sender; the engine writes no copy of them. Deliveries waiting for a
running turn are held in memory only.

## Known limits

A turn whose start the engine did not see reports only if its thread is
assigned and its first message is its assigner's. A delivery waiting when the
engine stops is not made; a turn that ends because its supplier stopped reports
as failed where its history can still be read, and otherwise as not made. The sender's title in a mark is the one the engine knew when
it sent it; the interface shows the sender's current title. A `read` cursor
whose turn is gone (the thread reverted under it) is refused. A report not made
is said in the turn only until the thread is read again (no supplier keeps it).
