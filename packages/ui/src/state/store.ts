// The interface's engine state: the engine's own (kept current from events) and
// which project and thread are selected. An application keeps its own state beside it.
import { createContext, createElement, useContext, useEffect, useMemo, useSyncExternalStore, type ReactNode } from "react";

import type { EngineClient, Host } from "../engine/client";
import type { EngineError, Event, Harness, Numbered, ProjectId, ThreadId, ThreadView, TurnId, TurnSettings, Workflow } from "../engine/types";
import { afterSend, emptyDraft, messageOf, type Draft } from "./drafts";
import { harnessNames } from "./harness";
import { applyEvent, applyToView, keepPlan, threadOf, type Model } from "./reduce";

export interface State {
  model: Model | null;
  project: ProjectId | null;
  thread: ThreadId | null;
  workflows: Record<ProjectId, Workflow[]>;
  error: string | null;
  /** Each composer's draft, by `draftKey`. */
  drafts: Record<string, Draft>;
}

/** The events kept for a thread with no view yet, at most. */
const EARLY = 2000;

export class Store {
  private state: State = { model: null, project: null, thread: null, workflows: {}, error: null, drafts: {} };
  private listeners = new Set<() => void>();
  private eventListeners = new Set<(event: Event, before: State) => void>();
  private stop: (() => void) | null = null;
  /** Counts disposals: what an earlier start, read or listener began is dropped. */
  private generation = 0;
  private starting: Promise<void> | null = null;
  /** While the snapshot is read: the events that arrive meanwhile. */
  private held: Numbered[] | null = [];
  /** The highest number the host has marked as sent. */
  private marked = 0;
  /** Events received while the snapshot was read, until they are told to `onEvent`; kept
   * across a recovery that fails, so each is told once. */
  private untold = new Map<number, Event>();
  /** The failure of the last recovery, shown until one succeeds. */
  private recoveryError: string | null = null;
  /** While a thread is read: the events that arrive meanwhile, for each read. */
  private reads = new Set<Numbered[]>();
  /** Each thread's latest read: an earlier one that answers later, or one begun before a disposal, is dropped. */
  private latestRead = new Map<ThreadId, number>();
  private readsBegun = 0;
  private retained = new Map<ThreadId, number>();
  /** Events of each thread that has no view, or one read from before them (a new thread's first
   * read): applied when a view is read. */
  private early = new Map<ThreadId, Numbered[]>();
  private provisional = new Set<ThreadId>();
  /** Each project's read of its workflows under way. */
  private workflowReads = new Map<ProjectId, Promise<void>>();

  constructor(
    readonly engine: EngineClient,
    readonly host: Host,
  ) {}

  get = () => this.state;
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };
  /** Every engine event after it is applied, with the state before it. */
  onEvent(listener: (event: Event, before: State) => void) {
    this.eventListeners.add(listener);
    return () => void this.eventListeners.delete(listener);
  }

  /** Follows the engine: listens first, then reads the snapshot and applies the events after it.
   * Once: a start while one is under way is that one. */
  start(): Promise<void> {
    return (this.starting ??= this.follow(this.generation));
  }
  /** Stops following; what is under way is dropped. A later `start` follows again. */
  dispose() {
    this.generation++;
    this.starting = null;
    this.stop?.();
    this.stop = null;
    this.held = [];
    this.marked = 0;
    this.untold.clear();
    this.reads.clear();
    this.latestRead.clear();
    this.early.clear();
    this.provisional.clear();
    this.workflowReads.clear();
  }

  private async follow(generation: number) {
    const current = () => generation === this.generation;
    const stop = await this.engine.subscribe(
      (n) => current() && this.receive(n),
      (m) => current() && this.mark(m.last),
    );
    if (!current()) return stop();
    this.stop = stop;
    await this.resync(generation);
    if (current() && this.state.project) void this.loadWorkflows(this.state.project);
  }

  private receive(n: Numbered) {
    for (const read of this.reads) read.push(n);
    if (this.held) return this.hold(n);
    const seq = this.state.model!.snapshot.seq;
    if (n.seq <= seq) return;
    if (n.seq !== seq + 1) {
      this.recover();
      return this.hold(n);
    }
    this.apply(n);
  }

  /** Holds an event received while the snapshot is read, to apply after it and tell `onEvent`. */
  private hold(n: Numbered) {
    this.held?.push(n);
    this.untold.set(n.seq, n.event);
  }

  /** The host sent events through `last`: any not received are read again. */
  private mark(last: number) {
    this.marked = Math.max(this.marked, last);
    if (!this.held && last > this.state.model!.snapshot.seq) this.recover();
  }

  /** Reads again after a gap or a mark ahead. A failure is shown, and tried again
   * (after 0.25 s, doubling to 4 s) while the host has marked events not received. */
  private recover(attempt = 0) {
    const generation = this.generation;
    void this.resync(generation).then(
      () => {
        if (generation !== this.generation) return;
        if (this.recoveryError && this.state.error === this.recoveryError) this.set({ error: null });
        this.recoveryError = null;
      },
      (e) => {
        if (generation !== this.generation) return;
        this.held = null;
        this.recoveryError = describe(e);
        this.set({ error: this.recoveryError });
        setTimeout(() => {
          const behind = this.state.model && this.marked > this.state.model.snapshot.seq;
          if (generation === this.generation && !this.held && behind) this.recover(attempt + 1);
        }, Math.min(250 * 2 ** attempt, 4000));
      },
    );
  }

  /** Reads the snapshot and every thread in view again; at the start, or once events were missed.
   * The events that arrived meanwhile are applied after it, and told to `onEvent`. A snapshot
   * that misses events received or marked is read again (after 0.25 s, doubling to 4 s). */
  private async resync(generation: number) {
    this.held ??= [];
    // Every event received from now is told to `onEvent` once, the snapshot holding it or not;
    // at the start, those after the snapshot.
    const applied = this.state.model?.snapshot.seq ?? null;
    let model: Model;
    let read = 0;
    for (let tries = 0; ; tries++) {
      if (tries) {
        await new Promise((resolve) => setTimeout(resolve, Math.min(250 * 2 ** (tries - 1), 4000)));
        if (generation !== this.generation) return;
      }
      const snapshot = await this.engine.snapshot();
      read = snapshot.seq;
      if (generation !== this.generation) return;
      const after = this.held.filter((n) => n.seq > snapshot.seq);
      const gap = after.some((n, i) => n.seq !== snapshot.seq + i + 1);
      if (gap || this.marked > snapshot.seq + after.length) continue;
      // Keep each mounted view on screen until its replacement is read.
      model = { snapshot, views: {} };
      for (const { id } of snapshot.threads) {
        const shown = this.state.model?.views[id];
        if (shown && this.inView(id)) model.views[id] = shown;
      }
      for (const n of after) model = applyEvent(model, n.event, n.seq);
      break;
    }
    this.held = null;
    for (const id of [...this.early.keys()]) if (!model.snapshot.threads.some((t) => t.id === id)) this.dropEarly(id);
    const told = [...this.untold].filter(([seq]) => seq > (applied ?? read)).sort(([a], [b]) => a - b);
    this.untold.clear();
    const before = this.state;
    const { project, thread } = before;
    const projects = model.snapshot.projects;
    const keptProject = projects.some((p) => p.id === project) ? project : (projects[0]?.id ?? null);
    const keptThread = model.snapshot.threads.some((t) => t.id === thread && t.project === keptProject) ? thread : null;
    this.set({ model, project: keptProject, thread: keptThread });
    for (const [, event] of told) for (const listener of this.eventListeners) listener(event, before);
    const shown = model.snapshot.threads.filter(({ id }) => this.inView(id));
    await Promise.all(shown.map(({ id }) => this.reload(id)));
  }

  private apply({ seq, event }: Numbered) {
    const before = this.state;
    this.untold.delete(seq);
    this.set({ model: applyEvent(before.model!, event, seq) });
    this.keepEarly({ seq, event });
    // Codex's history of a completed turn replaces what the view gathered while it ran; a stopped
    // or failed turn keeps it (Codex may not have kept a reply cut short).
    if (event.type === "turnEnded" && event.state.state === "completed" && this.inView(event.thread)) void this.reload(event.thread, event.turn);
    if (event.type === "thread" && this.inView(event.thread.id) && event.thread.unread) this.markRead(event.thread.id);
    if (event.type === "threadRemoved" && event.thread === this.state.thread) this.set({ thread: null });
    if (event.type === "projects" && !event.projects.some((p) => p.id === this.state.project)) this.set({ project: event.projects[0]?.id ?? null, thread: null });
    for (const listener of this.eventListeners) listener(event, before);
  }

  private keepEarly(n: Numbered) {
    if (n.event.type === "threadRemoved") return this.dropEarly(n.event.thread);
    const thread = threadOf(n.event);
    if (!thread) return;
    if (!this.state.model!.views[thread] || this.provisional.has(thread)) {
      const kept = this.early.get(thread) ?? [];
      kept.push(n);
      if (kept.length > EARLY) kept.shift();
      this.early.set(thread, kept);
    }
  }

  private dropEarly(thread: ThreadId) {
    this.early.delete(thread);
    this.provisional.delete(thread);
  }

  private set(patch: Partial<State>) {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) listener();
  }

  /** Runs an engine call; a failure is shown once. */
  async attempt<T>(call: () => Promise<T>): Promise<T | undefined> {
    try {
      const value = await call();
      if (this.state.error) this.set({ error: null });
      return value;
    } catch (e) {
      this.set({ error: describe(e) });
      return undefined;
    }
  }
  dismissError() {
    this.set({ error: null });
  }

  draft(key: string): Draft {
    return this.state.drafts[key] ?? emptyDraft;
  }
  editDraft(key: string, change: Partial<Draft> | ((d: Draft) => Partial<Draft>)) {
    const d = this.draft(key);
    this.set({ drafts: { ...this.state.drafts, [key]: { ...d, ...(typeof change === "function" ? change(d) : change) } } });
  }
  /** Sends the draft of `key` (a thread's, or the project's new thread's), one at a time. Once the
   * engine has it, what it took leaves the draft; refused, nothing does. A new thread's draft goes
   * on with the thread, which is selected. */
  async sendDraft(key: string, project: ProjectId, thread: ThreadId | null, harness: Harness, settings: TurnSettings, open?: OpenThread) {
    const d = this.draft(key);
    if (d.sending || !d.text.trim()) return;
    const taken = { text: d.text, attachments: d.attachments, threads: d.threads, workflow: d.workflow };
    this.editDraft(key, { sending: true });
    const message = messageOf(d);
    if (thread) {
      const ok = await this.attempt(async () => {
        await this.engine.send(thread, message, settings);
        return true;
      });
      this.editDraft(key, (now) => (ok ? afterSend(now, taken) : { sending: false }));
      return;
    }
    const id = await this.attempt(() => this.engine.startThread(project, harness, message, settings));
    if (!id) return this.editDraft(key, { sending: false });
    const drafts = { ...this.state.drafts, [id]: afterSend(this.draft(key), taken) };
    delete drafts[key];
    this.set({ drafts });
    if (open) await open(id);
    else await this.selectThread(id);
  }

  /** Asks the person for a folder, adds it as a project and selects it. */
  async addProjectFolder() {
    const path = await this.host.pickFolder();
    if (!path) return;
    const project = await this.attempt(() => this.engine.addProject(path));
    if (project) this.selectProject(project.id);
  }

  /** Keep a mounted thread current without changing the store's selection. */
  retainThread(thread: ThreadId) {
    const count = this.retained.get(thread) ?? 0;
    this.retained.set(thread, count + 1);
    if (this.state.model && !count && thread !== this.state.thread) {
      if (!this.state.model.views[thread]) void this.reload(thread);
      if (this.state.model.snapshot.threads.find((t) => t.id === thread)?.unread) this.markRead(thread);
    }
    let released = false;
    return () => {
      if (released) return;
      released = true;
      const left = this.retained.get(thread)! - 1;
      if (left) this.retained.set(thread, left);
      else this.retained.delete(thread);
    };
  }

  inView(thread: ThreadId) {
    return this.state.thread === thread || this.retained.has(thread);
  }

  selectProject(project: ProjectId) {
    this.set({ project, thread: null });
    void this.refreshWorkflows(project);
  }
  async selectThread(thread: ThreadId) {
    const summary = this.state.model?.snapshot.threads.find((t) => t.id === thread);
    this.set({ thread, project: summary?.project ?? this.state.project });
    if (summary) void this.refreshWorkflows(summary.project);
    if (!this.state.model?.views[thread]) await this.reload(thread);
    if (summary?.unread) this.markRead(thread);
  }
  /** Reads the thread again, with the events after the read applied: those that came during it, and
   * those kept from before it while the thread had no view. The latest read of a thread wins; an
   * earlier one still gives a thread with no view its view. After `completed` ends, the plan the view
   * holds for it is kept: Codex leaves it out of the history. A read that fails leaves the view as
   * the events made it, and says so only if the thread in view has none. */
  async reload(thread: ThreadId, completed?: TurnId) {
    const ticket = ++this.readsBegun;
    const generation = this.generation;
    const latest = () => this.latestRead.get(thread) === ticket;
    const viewless = () => !this.state.model?.views[thread];
    this.latestRead.set(thread, ticket);
    const began = this.state.model?.snapshot.seq ?? 0;
    const during: Numbered[] = [];
    this.reads.add(during);
    let read: ThreadView;
    try {
      read = await this.engine.readThread(thread);
    } catch (e) {
      // Said only for the thread in view, and when it is the latest read or the thread has no view.
      const shown = this.inView(thread) && ((latest() && !completed) || viewless());
      if (generation === this.generation && shown) this.set({ error: describe(e) });
      return;
    } finally {
      this.reads.delete(during);
    }
    if (!this.state.model || generation !== this.generation || (!latest() && !viewless())) return;
    if (this.state.error) this.set({ error: null });
    // A gap: the snapshot is read again, and this thread with it if it is in view.
    const from = Math.max(read.seq, began);
    if (during.filter((n) => n.seq > from).some((n, i) => n.seq !== from + i + 1)) return;
    if (!this.state.model.snapshot.threads.some((t) => t.id === thread)) return;
    // The read holds every event through its number; the rest apply on top.
    // Those before the read began are the ones kept while the thread had no view (or a view from before them).
    const kept = (this.early.get(thread) ?? []).filter((n) => n.seq > read.seq && n.seq <= began);
    const after = [...kept, ...during.filter((n) => n.seq > read.seq)];
    // The plan a completed turn had live: in the view, or in the events kept while there was none.
    const held = this.state.model.views[thread] ?? (this.early.get(thread) ?? []).reduce<ThreadView>((v, n) => applyToView(v, n.event), { ...read, turns: [] });
    let view: ThreadView = completed ? keepPlan(read, held, completed) : read;
    for (const { seq, event } of after) if (threadOf(event) === thread) view = { ...applyToView(view, event), seq };
    this.set({ model: { ...this.state.model, views: { ...this.state.model.views, [thread]: view } } });
    // A view read from before what the store had: its events are kept until a later read holds them.
    if (read.seq < began) this.provisional.add(thread);
    else {
      this.provisional.delete(thread);
      this.early.delete(thread);
    }
  }
  /** The project's workflows, read once; `refreshWorkflows` reads them again. */
  async loadWorkflows(project: ProjectId) {
    if (this.state.workflows[project]) return;
    await this.refreshWorkflows(project);
  }
  /** Reads the project's workflows again, so ones added or removed since show; the list read
   * before stays until then. Asked again while a read is under way, that read is the answer. */
  refreshWorkflows(project: ProjectId): Promise<void> {
    const reading = this.workflowReads.get(project);
    if (reading) return reading;
    const generation = this.generation;
    // A read that ends after a dispose (or a start since) changes nothing: not the list, nor the error.
    const current = () => generation === this.generation;
    // A client that throws instead of rejecting is answered the same way.
    let asked: Promise<Workflow[]>;
    try {
      asked = this.engine.workflows(project);
    } catch (e) {
      asked = Promise.reject(e);
    }
    const read: Promise<void> = asked
      .then(
        (list) => {
          if (current()) this.set({ workflows: { ...this.state.workflows, [project]: list }, ...(this.state.error ? { error: null } : {}) });
        },
        (e) => {
          if (current()) this.set({ error: describe(e) });
        },
      )
      .finally(() => this.workflowReads.get(project) === read && this.workflowReads.delete(project));
    this.workflowReads.set(project, read);
    return read;
  }
  /** Marks the thread read; its success leaves a shown error be. */
  private markRead(thread: ThreadId) {
    void this.engine.markRead(thread).catch((e) => this.set({ error: describe(e) }));
  }
}

export function describe(error: unknown): string {
  if (error && typeof error === "object" && "kind" in error) {
    const e = error as Partial<EngineError>;
    if (e.kind === "notFound") return `Not found: ${e.what}`;
    if (e.kind === "unavailable" && e.harness && Object.hasOwn(harnessNames, e.harness) && typeof e.message === "string") {
      const name = harnessNames[e.harness];
      return e.message.includes(name) ? e.message : `${name} — ${e.message}`;
    }
    if ("message" in e && typeof e.message === "string") return e.message;
  }
  return error instanceof Error ? error.message : String(error);
}

export const StoreContext = createContext<Store | null>(null);

type OpenThread = (thread: ThreadId) => void | Promise<void>;
const ScopeContext = createContext<{ get: () => State; open?: OpenThread } | null>(null);

/** Provides the store after the first snapshot, without adding any markup. */
export function EngineProvider({ store, fallback = null, children }: { store: Store; fallback?: ReactNode; children?: ReactNode }) {
  const ready = useSyncExternalStore(store.subscribe, () => store.get().model !== null);
  return createElement(StoreContext.Provider, { value: store }, createElement(ScopeContext.Provider, { value: null }, ready ? children : fallback));
}

export interface ConversationScopeProps {
  project: ProjectId;
  /** Null for a new thread in this project. */
  thread: ThreadId | null;
  /** Where links, a fork or a new thread open. Defaults to the store's selection. */
  onOpenThread?: OpenThread;
  children: ReactNode;
}

/** A host-controlled view of one conversation. It shares the store, subscriptions and drafts. */
export function ConversationScope({ project, thread, onOpenThread, children }: ConversationScopeProps) {
  const store = useStoreHandle();
  const valid = useStore((s) => !!s.model?.snapshot.projects.some((p) => p.id === project)
    && (!thread || s.model.snapshot.threads.some((t) => t.id === thread && t.project === project)));
  useEffect(() => {
    if (!valid) return;
    void store.loadWorkflows(project);
    if (thread) return store.retainThread(thread);
  }, [store, valid, project, thread]);
  const scope = useMemo(() => {
    let previous: State;
    let scoped: State;
    return {
      open: onOpenThread,
      get() {
        const state = store.get();
        if (previous !== state) {
          previous = state;
          scoped = { ...state, project, thread };
        }
        return scoped;
      },
    };
  }, [store, project, thread, onOpenThread]);
  return valid ? createElement(ScopeContext.Provider, { value: scope }, children) : null;
}

/** A host-controlled conversation leaves page-wide keys and focus to its host. */
export function useScopedConversation() {
  return useContext(ScopeContext) !== null;
}

export function useOpenThread(): OpenThread {
  const store = useStoreHandle();
  return useContext(ScopeContext)?.open ?? ((thread) => store.selectThread(thread));
}

/** Also usable by a panel composed outside a provider. */
export function useInView() {
  const store = useContext(StoreContext);
  const get = useContext(ScopeContext)?.get ?? store?.get;
  return useSyncExternalStore(store?.subscribe ?? unsubscribed, () => get && (get().thread ?? get().project));
}
const unsubscribed = () => () => {};

export function useStoreHandle(): Store {
  const store = useContext(StoreContext);
  if (!store) throw new Error("No store");
  return store;
}

export function useStore<T>(select: (state: State) => T): T {
  const store = useStoreHandle();
  const get = useContext(ScopeContext)?.get ?? store.get;
  return useSyncExternalStore(store.subscribe, () => select(get()));
}

/** The folder of the project in view. */
export const useProjectRoot = () => useStore((s) => s.model?.snapshot.projects.find((p) => p.id === s.project)?.path);
