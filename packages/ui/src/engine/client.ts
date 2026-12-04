// The interface's one way to the engine: one method per engine method, carried
// by a host transport (Tauri in an app; recorded engine data in tests).
import { engineEvent, type EngineCommand } from "./commands";
import type {
  Answer,
  Harness,
  HarnessOption,
  HarnessSettings,
  Message,
  Numbered,
  Project,
  ProjectId,
  RequestId,
  Snapshot,
  ThreadId,
  ThreadView,
  TurnId,
  TurnSettings,
  Workflow,
  WorkflowDocument,
  WorkflowId,
} from "./types";

/** One method per engine method, with the engine's own types. */
export interface EngineClient {
  snapshot(): Promise<Snapshot>;
  /** Every engine event from now on, numbered, in order, and the host's marks after them.
   * Resolves once listening, with a function that stops it. */
  subscribe(onEvent: (event: Numbered) => void, onMark?: (mark: Mark) => void): Promise<() => void>;

  signIn(): Promise<void>;
  cancelSignIn(): Promise<void>;
  signOut(): Promise<void>;

  addProject(path: string): Promise<Project>;
  removeProject(project: ProjectId): Promise<void>;
  workflows(project: ProjectId): Promise<Workflow[]>;
  /** A workflow's instructions, its `WORKFLOW.md`, with its name, summary and source from the same
   * read: only one of the project's workflows. */
  readWorkflow(project: ProjectId, workflow: WorkflowId): Promise<WorkflowDocument>;

  readThread(thread: ThreadId): Promise<ThreadView>;
  startThread(project: ProjectId, message: Message, settings: TurnSettings): Promise<ThreadId>;
  /** A native session's choices, refreshed after a setting changes. Optional on Codex-only hosts. */
  harnessOptions?(project: ProjectId, harness: Harness, thread: ThreadId | null, settings?: HarnessSettings): Promise<HarnessOption[]>;
  startHarnessThread?(project: ProjectId, harness: Harness, message: Message, settings: HarnessSettings): Promise<ThreadId>;
  sendHarness?(thread: ThreadId, message: Message, settings: HarnessSettings): Promise<void>;
  send(thread: ThreadId, message: Message, settings: TurnSettings): Promise<void>;
  interrupt(thread: ThreadId): Promise<void>;
  fork(thread: ThreadId, through: TurnId): Promise<ThreadId>;
  revert(thread: ThreadId, from: TurnId): Promise<void>;
  rename(thread: ThreadId, title: string): Promise<void>;
  archive(thread: ThreadId): Promise<void>;
  markRead(thread: ThreadId): Promise<void>;

  answer(request: RequestId, answer: Answer): Promise<void>;
  /** A file in the project, by absolute path or relative to it. */
  readFile(project: ProjectId, path: string): Promise<string>;

  /** Reads each managed harness's release channel; `updateAvailable` shows a newer version. */
  checkHarnessUpdates(): Promise<void>;
  /** Install and update return once accepted; progress and the result arrive as harness events. */
  installHarness(harness: Harness): Promise<void>;
  updateHarness(harness: Harness): Promise<void>;
  cancelHarnessInstall(harness: Harness): Promise<void>;
  rollbackHarness(harness: Harness): Promise<void>;
  /** Codex: restarts it on the installed version when nothing runs. */
  applyHarnessUpdate(harness: Harness): Promise<void>;
}

/** The number of the last event the host sent (`chirality_engine_tauri::Mark`): past the last
 * received, some were missed. */
export interface Mark {
  last: number;
}

/** How the interface reaches its host: a command with its arguments, and the host's events. */
export interface Transport {
  invoke<T>(command: EngineCommand, args?: Record<string, unknown>): Promise<T>;
  /** Calls `handler` with each payload of `event`. Resolves once listening, with a function that stops it. */
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void>;
}

/** What the desktop itself provides: dialogs, the browser, notifications. */
export interface Host {
  pickFolder(): Promise<string | null>;
  pickFiles(): Promise<string[]>;
  openUrl(url: string): Promise<void>;
  notify(title: string, body: string): Promise<void>;
}

/** The engine over a transport: each method is one command, events arrive as `engine`. */
export function createEngineClient(t: Transport): EngineClient {
  return {
    snapshot: () => t.invoke("snapshot"),
    subscribe: (onEvent, onMark) => t.listen<Numbered | Mark>(engineEvent, (p) => ("event" in p ? onEvent(p) : onMark?.(p))),
    signIn: () => t.invoke("sign_in"),
    cancelSignIn: () => t.invoke("cancel_sign_in"),
    signOut: () => t.invoke("sign_out"),
    addProject: (path) => t.invoke("add_project", { path }),
    removeProject: (project) => t.invoke("remove_project", { project }),
    workflows: (project) => t.invoke("workflows", { project }),
    readWorkflow: (project, workflow) => t.invoke("read_workflow", { project, workflow }),
    readThread: (thread) => t.invoke("read_thread", { thread }),
    startThread: (project, message, settings) => t.invoke("start_thread", { project, message, settings }),
    harnessOptions: (project, harness, thread, settings) => t.invoke("harness_options", { project, harness, thread, settings }),
    startHarnessThread: (project, harness, message, settings) => t.invoke("start_harness_thread", { project, harness, message, settings }),
    sendHarness: (thread, message, settings) => t.invoke("send_harness", { thread, message, settings }),
    send: (thread, message, settings) => t.invoke("send", { thread, message, settings }),
    interrupt: (thread) => t.invoke("interrupt", { thread }),
    fork: (thread, through) => t.invoke("fork", { thread, through }),
    revert: (thread, from) => t.invoke("revert", { thread, from }),
    rename: (thread, title) => t.invoke("rename", { thread, title }),
    archive: (thread) => t.invoke("archive", { thread }),
    markRead: (thread) => t.invoke("mark_read", { thread }),
    answer: (request, answer) => t.invoke("answer", { request, answer }),
    readFile: (project, path) => t.invoke("read_file", { project, path }),
    checkHarnessUpdates: () => t.invoke("check_harness_updates"),
    installHarness: (harness) => t.invoke("install_harness", { harness }),
    updateHarness: (harness) => t.invoke("update_harness", { harness }),
    cancelHarnessInstall: (harness) => t.invoke("cancel_harness_install", { harness }),
    rollbackHarness: (harness) => t.invoke("rollback_harness", { harness }),
    applyHarnessUpdate: (harness) => t.invoke("apply_harness_update", { harness }),
  };
}
