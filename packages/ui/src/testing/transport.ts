// A transport that plays data the real engine produced from Codex's recorded
// transcripts (crates/engine/src/testkit/export.rs) to the real client.
import { createEngineClient, type EngineClient, type Transport } from "../engine/client";
import { engineEvent, type EngineCommand } from "../engine/commands";
import type { Account, Answer, EngineError, Event, HarnessOption, Numbered, ProjectId, Snapshot, ThreadView, Workflow, WorkflowDocument, WorkflowId } from "../engine/types";
import { threadOf } from "../state/reduce";

export interface EngineData {
  before: Snapshot;
  events: Event[];
  /** The native session settings offered before its first send. */
  options?: HarnessOption[];
  configuredOptions?: HarnessOption[];
  after: Snapshot;
  /** Each thread view the scenario read, after how many of the events. */
  reads: { afterEvents: number; view: ThreadView }[];
  /** The workflows the engine found in the scenario's project. */
  workflows: Workflow[];
  /** Each of those workflows' instructions, as the engine read them, by id. */
  instructions: Record<WorkflowId, string>;
}

const notRecorded = { kind: "invalid", message: "not in the recording" };

/** `snapshot` with Codex's account as given. */
export function codexAccount(snapshot: Snapshot, account: Account): Snapshot {
  return { ...snapshot, harnesses: snapshot.harnesses.map((h) => (h.harness === "codex" ? { ...h, account } : h)) };
}

/** Plays recorded events on demand; records what the interface asks of it. */
export class ReplayTransport implements Transport {
  private listeners = new Set<(event: Numbered) => void>();
  private at = 0;
  /** Events emitted that the recording does not hold. */
  private emitted = 0;
  readonly answers: { request: string; answer: Answer }[] = [];
  /** Commands the recording has no answer for, by name. */
  readonly calls: EngineCommand[] = [];
  /** Each harness command, with the harness it named. */
  readonly harnessCalls: { command: EngineCommand; harness?: string }[] = [];
  readonly reads: string[] = [];
  readonly optionReads: Record<string, unknown>[] = [];
  /** Each send and start, with what it carried. */
  readonly sent: { command: EngineCommand; args: Record<string, unknown> }[] = [];
  /** Commands to answer with an error instead, as the engine refuses them. */
  readonly refuse = new Map<EngineCommand, EngineError>();
  /** The engine client over this transport. */
  readonly client: EngineClient = createEngineClient(this);

  constructor(
    readonly data: EngineData,
    private patch: (s: Snapshot) => Snapshot = (s) => s,
  ) {}

  /** Emits events, numbered as the engine numbered them, until `stop` accepts one (it is emitted too), or to the end. */
  play(stop: (event: Event) => boolean = () => false) {
    while (this.at < this.data.events.length) {
      const event = this.data.events[this.at++];
      const numbered = { seq: this.data.before.seq + this.at + this.emitted, event: structuredClone(event) };
      for (const listener of this.listeners) listener(numbered);
      if (stop(event)) return event;
    }
    return undefined;
  }
  /** Emits an event the recording does not hold, numbered next. */
  emit(event: Event) {
    this.emitted++;
    const numbered = { seq: this.data.before.seq + this.at + this.emitted, event: structuredClone(event) };
    for (const listener of this.listeners) listener(numbered);
  }
  get done() {
    return this.at >= this.data.events.length;
  }

  async listen<T>(event: string, handler: (payload: T) => void) {
    if (event !== engineEvent) return () => {};
    const listener = handler as unknown as (event: Numbered) => void;
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  }

  async invoke<T>(command: EngineCommand, args: Record<string, unknown> = {}): Promise<T> {
    return (await this.answer(command, args)) as T;
  }

  private async answer(command: EngineCommand, args: Record<string, unknown>): Promise<unknown> {
    const refused = this.refuse.get(command);
    if (refused) throw refused;
    if (["send", "start_thread"].includes(command)) this.sent.push({ command, args: structuredClone(args) });
    switch (command) {
      case "snapshot":
        return this.patch(structuredClone(this.data.before));
      case "read_thread":
        return this.readThread(args.thread as string);
      case "answer":
        this.answers.push({ request: args.request as string, answer: args.answer as Answer });
        return null;
      case "mark_read":
        return null;
      case "workflows":
        return structuredClone(this.data.workflows);
      case "read_workflow":
        return this.readWorkflow(args.project as ProjectId, args.workflow as WorkflowId);
      case "read_file":
        this.reads.push(args.path as string);
        return "hello\n";
      case "harness_options":
        this.optionReads.push(structuredClone(args));
        if (!this.data.options) throw notRecorded;
        return structuredClone((args.thread || args.settings ? this.data.configuredOptions : undefined) ?? this.data.options);
      case "try_start_turn":
        // Existing recordings cannot distinguish an ordinary send from an
        // explicit conditional start, even when the text and turn match.
        throw notRecorded;
      case "start_thread":
        return this.startThread();
      case "fork": {
        const next = this.data.events[this.at];
        if (next?.type !== "thread" || next.thread.forkedFrom !== args.thread) throw notRecorded;
        const fork = this.data.reads.find((r) => r.afterEvents === this.at + 1 && r.view.summary.id === next.thread.id);
        if (!fork || fork.view.turns.at(-1)?.id !== args.through) throw notRecorded;
        this.play(() => true);
        return next.thread.id;
      }
      case "add_project":
        throw notRecorded;
      default:
        if (command.includes("harness")) this.harnessCalls.push({ command, harness: args.harness as string | undefined });
        this.calls.push(command);
        return null;
    }
  }

  /** The recording's first thread, as the engine started it: its events up to its summary are played. */
  private startThread() {
    if (this.data.events.slice(0, this.at).some((e) => e.type === "thread")) throw notRecorded;
    const started = this.play((e) => e.type === "thread");
    if (started?.type !== "thread") throw notRecorded;
    return started.thread.id;
  }

  /** A recorded workflow and its instructions, as the engine reads them together: only for one of
   * the recording's projects, and a project's own workflow only for that project, from its own
   * `.chirality/workflows` (not that of a project inside it). */
  private readWorkflow(project: ProjectId, workflow: WorkflowId): WorkflowDocument {
    const owner = [...this.data.before.projects, ...this.data.after.projects].find((p) => p.id === project);
    if (!owner) throw { kind: "notFound", what: `project ${project}` };
    const own = `${owner.path}/.chirality/workflows/`;
    const found = this.data.workflows.find((w) => w.id === workflow && (w.source !== "project" || w.path.startsWith(own)));
    const body = found && this.data.instructions[workflow];
    if (!found || body === undefined) throw { kind: "notFound", what: `workflow ${workflow}` };
    return { workflow: structuredClone(found), body };
  }

  /** The engine's own read when there is one by now, or the next one when only summaries come
   * before it (as a read after a turn's end is); a thread not yet read has no turns. */
  private readThread(thread: string): ThreadView {
    const mine = this.data.reads.filter((r) => r.view.summary.id === thread);
    const next = mine.find((r) => r.afterEvents > this.at);
    const onlySummaries = next && this.data.events.slice(this.at, next.afterEvents).every((e) => e.type === "thread" || threadOf(e) !== thread);
    const read = mine.filter((r) => r.afterEvents <= this.at).at(-1) ?? (onlySummaries ? next : undefined);
    if (read) return structuredClone(read.view);
    const summary = [...this.data.events.slice(0, this.at)].reverse().find((e) => e.type === "thread" && e.thread.id === thread);
    if (summary?.type !== "thread") throw { kind: "notFound", what: thread };
    // As the engine reads a thread it started that Codex has not kept yet: numbered from before its first event.
    const first = this.data.events.findIndex((e) => threadOf(e) === thread);
    return { summary: structuredClone(summary.thread), turns: [], seq: this.data.before.seq + first };
  }
}
