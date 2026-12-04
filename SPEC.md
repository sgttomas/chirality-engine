# Chirality engine: specification

## Purpose

Chirality is an engine that gives an application a built-in agent working on
workflows. It runs the harness chosen for each thread and exposes conversations, workflows
and the person's part in them through one typed Rust API. With it come the
parts an application builds its interface from: a Tauri adapter and an
interface package. Each application composes the parts it wants.

The plain application is the Chirality App (`sgttomas/chirality-app`): the
standard layout, for using any Library workflow with the agent. The next is a
project-estimating application (decomposition, scopes, dependencies, basis of
estimate, cost estimate, schedule and resource loading); its integration is
out of scope here, but every engine decision should serve an application like
it.

## Goals

1. A person can do real work with an agent on a project folder, with the
   experience of a current agent interface, not a governance tool.
2. A workflow is a first-class thing to pick and use in a conversation.
3. The engine is embeddable: no dependency on an application or its framework,
   one typed API, and the parts use nothing the engine does not expose.
4. The code is exemplary: small modules, typed boundaries, tests on what each harness
   really sends, and nothing in it that does not serve a goal above.

## References

Learn the implementation from these. Read them before designing a part.

| Reference | Use it for | Where |
| --- | --- | --- |
| **T3 Code** | The pattern to follow: how a harness is wrapped, how Codex's app-server is driven, threads, forks, approvals and questions, diffs, the side panel, background work | `github.com/pingdotgg/t3code` (MIT) |
| **Chirality 3.0.1** | Design language only: layout, type, colour, spacing, the feel of the navigator and conversation | Chirality repository history, `projects/chirality-app-dev/frontend` at `cf4653526d2aa24976069275878f4fd4bedd0b9c` |
| **Chirality App v4** | Mostly what not to do (see Non-goals). Positive: what was learned about Codex (below) | `sgttomas/chirality-app`, tags `app-v4/reference-main`, `app-v4/reference-interface` |
| **Codex app-server protocol** | The supplier contract | Generated from Codex's reference version (the pin, below): `codex app-server generate-json-schema` and `generate-ts` |

Facts v4 established about the Codex app-server (re-check at the pin):
- Each conversation honours its own working folder, so one Codex process serves every project.
- The agent can ask the person a question (`item/tool/requestUserInput`), enabled in Default mode by a session setting; a question still outstanding when Codex ends is lost.
- A project marked trusted loads its own `AGENTS.md` and `.codex` settings, including MCP servers and shell start-up files.

## Harnesses

The person chooses a harness when creating a thread in a project, then chooses
among the models and settings that harness offers. A model offered by
Antigravity belongs to that Antigravity session, including when its name also
appears in another harness. The harness association outlives a change of
default and an application restart. Threads and callers from the Codex-only
engine continue to use Codex.

The engine exposes workflow selection, conversation reads, streamed items,
requests for the person, their answers and Stop through its typed API. Each
adapter translates its supplier’s protocol. The harness keeps the conversation
and supplies the settings and approval choices it supports. The engine may
persist routing information such as the project and native session identifier.
It reads conversation history from the supplier when reopening a thread.
The UI offers actions according to the harness’s capabilities. Fork, steer
and Codex access levels described below belong to Codex threads.

An application owns its domain tool catalog, authorization and results. The
engine gives its catalog to the selected harness and sends each admitted call
to its handler with the calling project, thread and turn. Codex receives
dynamic tools. Claude Code and Antigravity connect to an authenticated local
MCP server dedicated to each process. Discovery is allowed before the first prompt. Only
a running turn can dispatch a call. Stop, completion and shutdown withdraw
the turn’s authority. Reopening a native thread registers the current catalog
with a fresh endpoint. The application remains responsible for the outcome of
work it has already admitted if its caller disconnects.

Each harness starts independently. An absent executable, sign-in requirement
or startup failure affects the selected harness; other harnesses remain
usable. Authentication belongs to the supplier runtime.

No application bundles or supplies a harness. Each is the person's managed
install, which the engine installs and updates, or a host's `path_override`
(below).

### Installing and updating

Designed with the owner (2026-12-03) for v0.4.0. A breaking change, with no
deprecated forms kept. Types, folder layout and release channels are in
[`docs/harnesses.md`](docs/harnesses.md). Built: no bundled harness, each
harness's state, the active version read and leased, every launch through
the anchor, when Codex starts, the update check, install, update, cancel,
roll back and apply, and their Tauri commands and interface.

- **No bundled harness.** Codex, Antigravity and Claude Code are optional and
  equal. An application works with none, some or all of them installed. Each
  has a reference version, at which protocol types are generated and a
  release is qualified, and a minimum below which it is `Incompatible`.
- **Managed only.** The standard interface has one flow for every harness:
  Install, Ready, Update, Roll back. No file picker for an executable, no
  search of `PATH`. The person decides whether and when to update. An
  application can turn update checks off (offline, locked down) and can turn
  managed installs off; the snapshot says, per harness, whether it is
  managed, so the interface offers Install only where it works. A failed or
  cancelled update leaves the working version as it was. An update check
  that cannot reach a channel changes nothing.
- **Official releases, verified.** An install is the supplier's unmodified
  release from its official channel, checked against the checksum that
  channel publishes and by a version probe before it becomes active. Nothing
  is downloaded unless the person asks.
- **One shared folder.** Versions live in a user-level Chirality folder shared
  by every Chirality application (`<app-data>/Chirality/harnesses/<harness>/<version>/`),
  with `active.json`, replaced atomically, naming the version in use. The
  previous working version stays for one-press rollback, verified again
  before it is used. Older ones are removed once no process of any Chirality
  application is still running them; a supplier runtime that closes
  descriptors it did not expect drops its copy of the lease, so a version it
  runs can be removed while it is still exiting after its application
  crashed. An application may name another folder (tests, a contained host).
- **The person's own profiles.** Managed binaries are the official ones, so
  they use the person's ordinary supplier homes (`~/.codex`, `~/.claude`,
  `~/.gemini`): existing sign-ins and conversations carry over.
- **Running turns are not disturbed.** Download, checksum, extraction and
  probe happen beside the active version. An Antigravity or Claude Code
  process keeps the binary it started with; new sessions use the promoted
  version. Codex's one `app-server` moves to a newly active version
  (an update, a rollback, or another application's promotion) once no Codex
  turn or subagent runs, including one Codex started itself, confirmed
  with Codex before it stops. The snapshot shows the version it runs and that a
  restart is pending. The person can apply it at once when nothing runs;
  while something runs, applying is refused and stops nothing.
- **Codex never holds up the application.** Codex is not started when it is
  not installed. When it is installed and projects exist, it starts in the
  background as the application opens and lists their Codex threads, while
  everything else is already usable. With no project yet, it starts when a
  project is added, the person signs in, or a Codex thread is started.
  - *A returning Codex user* opens the application to their projects; their
    Codex threads appear once Codex has started, and the account is read
    then.
  - *A native-only user* (no Codex installed) opens to their projects and
    their Antigravity and Claude Code threads at once, and Codex is never
    started.
- **A path for tests and specialized hosts.** In Rust only, a host may name a
  harness's executable (`path_override`), as tests (`CHIRALITY_TEST_*`) and
  SWBPIPE do. Such a harness is not managed, and the standard interface has
  no such mode.

### Antigravity

The adapter runs Google’s unmodified CLI as `agy acp` using Agent Client
Protocol over stdio. Antigravity supplies its session identifiers, model and
configuration options, updates and permission choices. Its supported session
loading interface restores a conversation. The person signs in through
Antigravity. It is a managed install (or a host's `path_override`). `agy` updates itself in the background during
ordinary runs and documents no way to turn that off; a managed version's
folder is read-only, so an update it attempts cannot change that version and
rollback holds. The adapter projects live
activity from a prompt the engine started. A loaded history contains the
updates Antigravity replays; ACP replay does not supply a terminal status for
every past turn.

### Claude Code

The adapter runs Anthropic’s unmodified `claude` executable with its
programmatic streaming input and output. It is a managed install, run with
`DISABLE_AUTOUPDATER=1` so it does not update itself outside the person's
choice (or a host's `path_override`, run as it is). The person authenticates
directly in Claude Code with one of its built-in methods. Usage is billed to
that person’s Anthropic account or configured provider. The app does not
handle Claude.ai credentials or subscription tokens.

Claude Code supplies the model catalog and reasoning levels. Its tool
approval callback, question tools and interrupt operation are translated into
engine requests and events. A resumed process uses the original native
session ID in the same project. The adapter reads conversation messages from
Claude Code’s history to repopulate the view.

### Codex

The pin is Codex's reference version: `0.171.0` (`rust-v0.171.0`), the macOS
package `codex-package-aarch64-apple-darwin.tar.gz`, sha256
`58c88032ec446e72922d911d8f03773102da20c16a6059cf21f6744bce57f210`. The engine
starts `codex app-server` as a child process and speaks its JSON-RPC protocol
over stdio. Moving the pin is a deliberate change with the protocol types
regenerated. The pin names the version the engine is generated and qualified
at, and Codex's minimum, not a package any application ships.

The engine uses the person's own Codex home by default, as T3 Code does, so
sign-in, models and settings are shared with their Codex. An application may
give it another home, or run Codex itself and give the engine its transport
(an embedded engine, below).

## The engine

The following Codex contract continues to apply to Codex threads. Projects,
workflow discovery, the event stream and the interface event numbering are
shared across harnesses.

- **Codex process:** start, health, restart, stop; one process for all projects. After a restart, every project's threads are listed again. It starts in the background when installed and projects exist, otherwise when first needed, and not at all when Codex is not installed.
- **Harnesses (v0.4.0):** each harness's installation, any install or update in flight, runtime, whether it is managed, and for Codex the running version and a pending restart, in the snapshot and as an event; check for updates, install, update, cancel an install, roll back, apply an update.
- **Account:** read, sign in with ChatGPT through Codex, sign out.
- **Models:** the models Codex lists, each with its reasoning levels.
- **Projects:** folders the person adds; each thread belongs to one.
- **Threads:** list (from Codex, which keeps them), start, resume, fork, archive, rename; title as Codex gives it.
- **Subagents:** a thread an agent starts (Codex's multi-agent tools) is a thread of the snapshot with its parent (the thread that started it, never one it messaged), path (`/root/worker`) and, once Codex lists it, nickname; it is listed under that parent, never at the top. Neither its end nor its approval marks it unread: its parent tells what it did. It is read and followed live like any thread, and Stop works on it; a message to it is refused, as Codex refuses one. Archiving a thread archives its subagents, as Codex does.
- **Turns:** send a message with text, attachments (images, files) and the threads it mentions; steer or interrupt a running turn; model, reasoning level and access level per turn. A thread takes one send or Stop at a time, each carried through by the engine even if its caller gives up: a send while a turn runs (or starts) steers it, Stop during a start stops that turn, and after a Stop the thread waits for Codex to answer and end the turn, so the next send starts a new one. If Codex does neither within a while, the Stop is reported as not taken and the thread is let go; the next send goes to Codex as a start, which Codex takes as a steer if the turn still runs.
- **Events:** one typed stream of everything a thread does: agent text as it streams, reasoning summaries, plans, commands with output, file changes with diffs, tool calls, a subagent started, messaged, stopped or finished (naming it), waiting for subagents, turn start and end, errors. Each event is numbered; a gap means some were missed.
- **The person's part:** approvals (commands, file changes, permissions) and questions, each answered through the API; nothing is answered on the person's behalf. A subagent's approval names the subagent, which the snapshot holds under its parent.
- **Application tools:** the application gives the agent its own tools (in its own namespace: name, description, JSON Schema of the arguments) and its handler answers every call; Codex keeps a thread's tools with it through resume and fork. A subagent has its parent's tools; its call names the subagent's own thread and turn, and shows there.
- **Assignment between threads:** the engine's own tools (namespace `chirality`) on every Codex thread it starts, with which one thread assigns work to another, ordinary thread, threads message each other, and one reads another; see below.
- **Access:** Codex's own access levels (read only, ask, full access), nothing added.
- **Workflows:** discovered in the folders the application names (the Chirality Library, the project's own); listed with name, summary and source, each time they are asked for, so ones added or removed since show; a listed workflow's instructions (its `WORKFLOW.md`) read for the person together with its name, summary and source from the same read, and nothing outside the listed workflows; picked into a message so the agent follows it in that conversation.
- **Embedding:** for an application that runs Codex itself, a separate, small embedded engine over the application's transport: one thread, the application's tools only, calls answered through its event stream, and bounded memory; see below.
- **State:** a snapshot of everything the application shows (projects, threads, their status, what waits on the person), plus the event stream to keep it current. The snapshot, and each thread read, carries the number of the last event it holds. A read is Codex's history, numbered from before the read: every event after that number applies to it (an item it has as done stays done; text for an item it lacks begins that item), and when a turn of the thread in view completes, the thread is read again (keeping that turn's plan, which Codex leaves out of history). The engine keeps no copy of the conversation: text Codex did not keep (of a reply a Stop cut short) is in the live view, and not in the thread read again.

The API is Rust types. Bindings for an application's interface are generated
from them (TypeScript, in the interface package); nothing crosses as
hand-built JSON.

## The parts an application builds on

Versioned with the engine, so its types, the adapter and the interface move
together. An application pins one engine revision for all of them.

- **Tauri adapter** (`crates/tauri`, crate `chirality-engine-tauri`): one
  command per engine method (named `engine:<method>`), every engine event
  forwarded to the webview with a mark after each burst, the engine made when
  the app starts and its harness children shut down before the app exits. An application registers it on its
  Tauri builder (`plugin(config)` and `commands(its own handler)`), gives its
  own tools in the engine's setup, and reaches the engine from its own
  commands. Tested headless against the pinned Codex. It never waits for
  Codex at start. From v0.4.0 it has the harness commands
  (`engine:install_harness` and the rest).
- **Interface package** (`packages/ui`, package `@chirality/engine-ui`): the
  engine client over a host transport (invoke and listen; Tauri is one, recorded
  engine data another), the generated bindings, the engine half of the state,
  and the interface as parts. Each part works inside an application's own
  layout; the standard layout puts them together:
  - **Left:** projects, each with its threads; new thread; search; a mark on a thread that is running, finished, or waiting on the person.
  - **Centre:** the conversation. The person's messages, the agent's text rendered as Markdown, reasoning and tool activity folded, a plan when there is one, file changes as diffs. A composer with attachments, thread mentions (`@`), the harness picker on a new thread when more than one harness is ready (a thread keeps its own, and says why when it cannot run), the workflow picker (an application may name the workflows it lists before anything is typed, besides the project's own; a search finds every workflow; the list is read again each time it opens; each workflow shows its source beside its name, the project's own set apart, so same-name workflows are told apart and both stay listed; with a side panel that has the Workflow tab, each one's instructions can be read before it is picked, and the picked one's chip opens them), and one line of controls for the selected harness’s model and settings. Send becomes Stop while a turn runs.
  - **Mentions:** an `@` typed (at the start or after a space, over a selection too), or the `@` button (at the caret), lists the person's threads by project, the current project first, then the others by latest activity; in each, those running or needing the person first, then unread (finished or failed), then the rest, most recent first; a few per project until a title is typed, which filters every project's threads by title (spaces and all), and closes the list for good when none matches. Not the current thread, nor subagents. The list takes the composer's arrows, Enter, Tab and Escape (none while an input method composes), and closes when the composer loses focus or the caret moves. A picked thread is `@<title>` in the text and a removable chip, and its `@` opens nothing again; in the sent message each is a chip that opens it, by its current title (the one it was mentioned with when it is gone). Files are attached, not mentioned.
  - **Approvals and questions:** shown where the person will see them, answered in one or two presses, then out of the way.
  - **Right panel:** the diff of the thread's changes, a workflow's instructions (the one opened to read for this thread, or else the thread's workflow in use) under its name, summary and source, and a preview of a file the agent produced; an application adds its own tabs.
  - **Forks:** fork a thread at a message to try another path; the fork is a thread of its own, shown under its parent.
  - **Assignment:** an assigned thread is an ordinary thread at the top of the list; it shows the thread that assigned it. A message from another thread (a brief, a message, a report) shows as from that thread, by its title, which opens it; in the sender's conversation each `assign`, `message` and `close` names the other thread and opens it, and a `read` folds into the work as "Read <title>".
  - **Subagents:** listed under the thread that started them, folded unless one runs or waits on the person (one waiting, or open, is always shown), and their parent's mark counts theirs; each opens as a conversation, with a way back to its parent and Stop in place of the composer. In the parent, each start, message, stop and finish names the subagent and opens it, and an approval a subagent waits on is answered there too.
  - **Background:** several threads may run at once; a notice when one finishes or needs the person.
  - **Item views:** an application may show an item its own way: `ItemView`, a context exported from the package root, maps an item to a node, or to `null` or `undefined` for none (never `false`). `StandardLayout`'s `itemView` prop, when given, overrides an `ItemView` around the layout; when absent, that one applies. `TurnView` calls it once per item per render; an item with a node is a block of its own (keyed `item:${id}`), the work on either side still folded (`work:${id}`), and the split follows the answer as it changes. Items with no node and no standard view are dropped before grouping, and Working follows the last visible block. Designed for EPC and built (2026-11-22).
  - **First use:** each harness's state; install a harness unless one is ready (Install only where the harness is managed, with its progress and Cancel), sign in with ChatGPT when Codex is installed (enabled as soon as it is, before Codex has started), add a project folder (at once when Antigravity or Claude Code is ready, as each signs in through its own runtime), start. Nothing else; it works with none to three installed. A returning person with a project opens to the workspace while Codex starts, and stays in it while a harness runs, whatever its installation says of a later start, and while a running Codex turn or request waits on them after they are signed out.
  - **Harnesses (v0.4.0):** reached from a quiet button in the navigator, marked when an update is available or Codex runs another version; each managed harness with Install, or its version with Update when one is available (a quiet notice, no prompt) and Roll back when a previous version is kept; progress while installing or updating, with Cancel; for Codex, the running version when it differs, with Apply when nothing runs. Nothing else. Opening it, and opening the workspace while a managed harness is installed, checks for updates.

An application consumes both from this repository at a pinned revision (a git
dependency in Cargo, and `#<revision>::path:packages/ui` in npm), fetched with
the developer's own access; no registry.

## Assignment between threads

Designed with the owner (2026-11-21); built at Codex 0.171.0.

Codex's subagents are the agent's own helpers: they run inside its turn, and
the person can watch and stop them, but Codex refuses a message from the
person to one. Assignment is the other relation T3 Code has: one thread gives
work to another, ordinary thread; the two exchange messages; the person can
open, talk to and direct either. Codex does not offer it, so the engine
provides it, with tools of its own given to the agent as an application's are.

**What the agent can do.** Engine tools in the namespace `chirality`, on every
Codex thread the engine starts, beside the application's tools:

- `assign`: start a new thread, in this thread's project or another the
  person has added, with a title and a brief, optionally a workflow picked
  into the brief, and a model, reasoning level and access level. Each is the
  assigner's own unless the call names another. Model and reasoning may be
  higher or lower, as the person directed. Access may be lower; a higher one is
  not given by the call: the thread starts at the assigner's level and its
  agent asks the person through Codex's own permission request. Returns the
  new thread's id.
- `message`: send text to any thread, by id, to start or continue an exchange.
- `threads`: the threads the agent can address: the person's projects' threads,
  most recently active first, each with its title, project, whether it is
  running, idle or waiting on the person, and its relation to this one
  (assigned by it, assigned it, or none); and the projects, by name and path.
- `read`: another thread (any the person has, in any project, a subagent's
  too; not the caller's own), without waking it or queuing anything there:
  its title, project, status (running, waiting on the person, idle, failed)
  and last error (the one the engine saw, or else the latest turn's in
  history, if it failed), then its items newest first; a thread Codex has not
  kept yet has its header and no items. `view: messages`
  (the default) gives the person's messages, messages from other threads with
  their sender, a completed turn's final reply (its last message that is not
  commentary), and, for a turn with none (running, stopped or failed), its
  latest message marked as an update with how that turn stands; `view:
  activity` adds the work and the agent's other messages: commands, file
  changes and tool calls, each named, with its status (in progress,
  completed, failed, declined) and output cut short. Every text in the answer,
  its header too, is cut to a size, a file change lists a few of its files, and
  the whole answer is kept to about 16 KB: the first item of a page is cut
  further until it fits (or, if it cannot, is said to be too large), so every
  page shows something or ends; no other item is added that does not fit. When
  there are more, the answer gives `before`, a cursor naming the turn and item
  it stopped at, which goes on from there however many turns have come since
  (pages are read until that turn is found, so an answer can have no items
  and still have more); a `before` that is not one a read gave, or is too
  long to be, is refused; `limit` bounds the items. Read
  from Codex a few turns at a time, newest first (`thread/turns/list`), each
  item built as it is added, until the answer is full, keeping nothing. Its description: read to see where a thread stands or what it did;
  message it to ask for its judgment or have it act.
- `close`: end an assignment this thread made; no more reports come from it.

A call is answered once its work is done (a thread started, a turn started
or a message queued), never after the turn it starts. A subagent has these
tools with its parent's, and its call is refused: Codex takes no message to a
subagent, so it could hear no report.

**What happens.**

- The brief is the assigned thread's first message, marked as from the
  assigning thread. A `message` is the same: a message in the receiving
  thread, marked with the sender's id and title, which the interface shows as
  from that thread, not from the person.
- When a turn the engine started with another thread's message (a brief, or
  any `message`, whether or not that thread assigned this one) ends, its last
  reply is delivered back to that thread as a message, with how the turn ended
  (completed, stopped, failed): a report. An assigned thread's turn that its
  assigner's mark opens reports too when the engine did not see it start
  (after a restart). A report's own turn reports nothing,
  so exchanges cannot go on by themselves. A `close` ends reports from a
  thread the closer assigned. Turns the person starts report nothing unless
  the agent sends a `message`. A thread without the engine's tools (started
  before them) is messaged like any, and its reply comes back without it
  calling anything.
- A message may mention threads: after its text, one part per thread,
  `<thread-ref id="<thread id>" title="<title>" project="<project>"/>` (escaped
  as the mark is), with the title and project as the engine knows them when it
  sends; read back from history into the message's `threads`, and left out of
  the title Codex's preview gives a new thread (only parts that are whole
  references; text that merely holds one stays). The engine keeps nothing of it.
- A message to an idle thread starts a turn in it; to a running one it waits
  until the engine has seen that turn end (it does not steer, nor start on a
  turn a Stop could not settle). Messages to a thread are delivered in order,
  each starting a turn of its own.
- A report is read from the ended turn in Codex's history, found by its id,
  whatever has started on the thread since. Who it goes to is known when the
  turn ends (the thread whose message the engine started it with, or else the
  assigner), and a thread's reports, from every thread, come in the order
  their turns ended; no thread's reports wait on another's. Only the reads of
  history a report needs have a deadline, 30 seconds; a report found is
  delivered as any message is. A report owed (the engine started the turn
  with the recipient's message) that cannot be made, because a read failed or
  took longer or the turn is not among the thread's latest 100, is said in that
  turn as an error item; neither the turn nor the thread changes. A report not
  known to be owed (an assigned thread's turn the engine did not start) says
  nothing. A report whose thread or recipient went from the engine (archived,
  its project removed) after its turn ended is not made, even if it is back.
- A delivered turn runs with the receiving thread's settings as they are when
  it starts (a report's, the assigner's). The engine knows a thread's access
  once it has started a turn there; until then (after a restart, a listing)
  the turn has no more than Ask, the sender's, or the access Codex resumed or
  forked the thread with, and is read only where Codex did not say. A sender
  or reporter whose access the engine does not know counts as read only. The
  person's own sends are unchanged.
- A delivery is made only while its sender is there and, for a report from a
  thread the receiver assigned, the assignment is open: archiving either
  thread drops what waits. A delivery
  Codex refuses after it waited is told on the receiving thread; one whose
  `turn/start` was sent and not answered before Codex stopped is looked for
  among that thread's turns after the latest it had then, before it is tried
  again.
- Approvals and questions in an assigned thread go to the person on that
  thread, as on any thread. Its assigner is not told; it hears when the turn
  ends.
- Archiving either thread ends the assignment. A subagent cannot assign or
  message (its call is refused, and it and its parent go on).

**What the person sees.** Assigned threads are ordinary threads, at the same
level in the list. Each shows which thread assigned it; the assigner's
conversation shows each `assign` and `message` as an item that opens the other
thread. The person can open, send to and stop either, at any time.

**The mark.** A brief, message or report is a message whose first part is
`<thread-message from="<thread id>" title="<title>"/>` (with
`report="completed|stopped|failed"` on a report), then the text. The engine
reads it from history into the message's sender (`from`), and from the
listing's preview into the assigned thread's summary (`assignedBy`); the
reverse relation is the threads that name a thread there. A fork has its
source's first message, and is not an assignment; the listing does not say
whether a thread is a fork (`forkedFromId` is null there), so a listed thread
with a mark is read (`thread/read` says) before it is taken as assigned. The
first text after the mark is the message's text whatever it says.

**What the engine keeps.** Nothing Codex does not. The relation is read from
the assigned thread's first message, which names its assigner (Codex's thread
listing carries it as the preview). Reports and messages are messages in
Codex's history. Deliveries waiting for a running turn are held in memory: a delivery waiting when the app quits is
not made, and the person finds the result in the assigned thread.

**Established at the pin (0.171.0).** The listing's preview is the first
message's parts joined without a separator and kept whole (a 30,000-character
first message, also after Codex restarts), so the mark comes first and is read
from there. The engine starts a thread and its turn while it answers a tool
call: the calling turn went on and ended first. A
thread started without these tools cannot use them: Codex answers the model
`unsupported call` and never asks the engine, and offers no way to add tools
to a thread (its own `replace_dynamic_tools` is not in the app-server API); a
fork keeps them. `features.multi_agent_v2_dynamic_tools=true` gives a new subagent all
of its parent's tools, the engine's and the application's (Codex gives one all
or none, and none without the setting); a subagent's call comes to the engine
on its own thread and turn. Multi-agent v2 has no depth limit (`agent_max_depth` is v1's): a subagent has the tools to start subagents whenever its model declares v2, as every current model does. The engine passes `features.multi_agent_v2.max_concurrent_threads_per_session=8` (eight threads at once to a session, the parent's included; Codex's default is four) and a subagent usage hint, in place of the model's own, telling a subagent to do its task, report to its parent and start no subagents of its own; an application's own settings come after these and win. Codex announces a turn's end before
the next `turn/start` is taken as a new turn: a start sent once the end is
heard begins a turn, never steers; and a turn's first message and last reply
are in its history (`itemsView: summary`) once its end is heard.
`thread/resume` and `thread/fork` answer with the sandbox Codex loaded the
thread with: a read only or full access thread's own, and read only for one
the engine ran at Ask in a folder Codex does not trust, so it bounds an access
but does not give it. The engine keeps it for as long as Codex has the thread
loaded.

**Decided by the owner (2026-11-21).** Turns the person starts in an assigned
thread report nothing back. The assigning agent gives the assigned thread its
own model and reasoning level unless directed otherwise, and may give higher
or lower ones; higher access is asked of the person, as above. Any thread may
message any thread, in any project; in practice agents do so when directed, or
with the threads they assigned or were assigned by. No bound on turns started
by deliveries: the person sees every running thread and can stop any; one is
added only if exchanges that do not end are seen.

**Decided by the owner (2026-11-22).** Subagents get the application's tools,
never the engine's: the engine refuses those to them. A turn another thread's
message started reports back to that thread whether or not it assigned this
one (replacing, for those turns, the 2026-11-21 rule that only the assigner's
turns report); turns the person starts still report nothing. The composer's
`@` mentions threads only (files are attached), and a message carries the
threads it mentions to the agent. `threads` lists by most recent activity, as
`@` does. `read` is included, for effective orchestration: an orchestrating
thread sees where a worker or subagent stands without waking it; `message` is
still how threads ask for judgment or action.

## Embedding under containment

An application that runs Codex itself, as SWBPIPE does, uses the separate
embedded engine (`crates/embedded`, crate `chirality-engine-embedded`,
re-exported as `chirality_engine::embedded`) designed in
[`docs/embedding.md`](docs/embedding.md). Its steps 1 and 2 are built.

Step 3, designed for v0.4.0, moves into the engine what each contained host
would otherwise rebuild:
- a shared executable probe and launch anchor (`probe`, `Anchor`; built),
  used by every harness launch too: nothing runs before its digest is checked, and
  the version probe and every launch go through the anchor, which executes
  the file it opened and hashed (by descriptor, by file identity, or through
  a handle that refuses writers, per platform), never a path looked up
  again. Where a platform cannot establish that, the launch fails with a
  typed error. A process that can write the file and changes it in place
  while the anchor holds it is outside what macOS and Linux can enforce
  without privilege; managed versions are read-only to narrow that;
- typed classifications of each refusal (`RefusalReason`) and item
  (`ItemActivity`), every item in a turn scanned, with no JSON for the host
  to parse again;
- an opt-in policy that closes on anything outside the catalog
  (`EmbeddedPolicy::StrictCatalogOnly`);
- one terminal cause (`TerminationCause`), fixed codes with a fixed
  precedence, that a host's own refusal outranks and that stays readable
  after close, with frames still queued when Codex's pipe ends classified
  before the end is recorded.

The domain tool catalog and its meaning, authorization and outcomes, OS
sandboxing, model relays, credentials and the application's own wording stay
with the application. The probe, the anchor and the cause are not specific to
Codex, so a contained session on another harness can use them.

## Known limits

- Each open Antigravity or Claude Code thread or prepared project draft has its own CLI process. Removing the project or quitting the app releases these processes.

- Assignment: a thread started before the engine had its tools (or by another client) cannot assign, message or read; Codex tells its agent the call is unsupported. A turn whose start the engine did not see (another client's) reports only if its thread is assigned. A subagent's task is not in its history, so a read of one starts at its work. A `read` cursor whose turn is gone (the thread reverted under it) is refused. A report not made is said in the turn only until the thread is read again (Codex does not keep it). A project removed and added back while a report's recipient is being resumed for it can still receive that report. A mentioned thread's title and project are those the engine knew when the message was sent. A delivery waiting when the engine stops is not made, and a turn that ends because Codex stopped reports nothing. The sender's title in a mark is the one the engine knew when it sent it (none for a thread Codex has not yet titled); the interface shows the sender's current title. A message the person writes that begins with a mark is shown as from that thread; its turn reports only if that thread assigned this one. After a restart, a close is found by reading the assigner's history, once per report.
- A legacy-history exchange can stay doubled in a view the person switches away from while its read is pending, and can show doubled briefly before the completion read returns.
- Text or a plan that streamed before a successful read whose history does not yet hold it (a thread opened mid-reply, a follow-up sent before a completion read returns) is missing from the view until its item completes, and stays missing if the person stops the turn first.
- A Stop sent after a Stop that timed out and a send that went to Codex as `turn/start` can name the old turn.
- Threads in Codex's older (legacy) history format are not supported.
- The engine ends only the Codex process it started: what Codex starts (a plugins fetch; `codex-code-mode-host`, which Codex puts in a process group of its own) can outlive it. A later change starts Codex in a group of its own and kills the group while Codex is still unreaped (so its id cannot have been reused), on shutdown and when Codex dies; a child in a group of its own still outlives it.
- Codex's refusals (of a thread it no longer has, or a turn it does not know) reach the person in Codex's words.
- A draft edited in a just-created thread while its first send is still being accepted can be replaced by the moved draft, and an attachment picked across that moment can land in the project's next new thread.
- A project's thread listing in flight when a thread is archived can list it again until the next listing.
- Subagents (Codex 0.171.0, multi-agent v2): the person cannot message one (Codex refuses), and one cannot ask the person a question (Codex refuses it to the agent). The task and messages an agent gives a subagent are in neither thread's history. Stopping a subagent does not tell its parent, and stopping the parent does not stop its subagents. The nickname is known once Codex lists the subagent. A subagent's settings shown are those of the turn that started it. A subagent is told not to start subagents of its own, but nothing stops one that does. A fork has no subagents, and a revert leaves the reverted turn's subagents listed. After Codex restarts, a subagent is read but runs again only once its parent is resumed. Live, an agent's wait for a subagent comes before the subagent's finish; read again, after it.

## Non-goals

These are what made v4 unusable. None of them is built.

- Explanatory text, warnings and disclosures the person did not ask for.
- A records store, ledger, or second source of truth for what a harness already keeps.
- A permission or trust model of our own on top of a harness’s own permission system.
- State words and counters the person has to interpret.
- Requirements, tests or reviews about the wording of the interface.
- Hand-shaped data between engine and interface.
- Files over about 600 lines; one module doing several jobs.
- Stages, staleness tracking, or a declared workflow position. These may come later, in an application that shows it needs them.

## Done means

- A person installs a harness from inside the app (from v0.4.0), signs in, adds a project, picks a model and reasoning level, picks a workflow, works through it with the agent, approves what it asks, answers its questions, reviews its changes as diffs, forks to try an alternative, and comes back after quitting to find every thread where it was.
- The parts use the engine only through its API, and every application uses the engine and the parts the same way.
- Engine tests run the pinned Codex against a local stub model. Additional adapter tests exercise the unmodified runtimes with scratch profiles and record which steps require the owner’s sign-in. Interface tests use data the engine itself produced.
