// The interface's one way to the engine: one method per engine method, carried
// by a host transport (Tauri in an app; recorded engine data in tests).
import { engineEvent, operations, type EngineCommand, type Operations } from "./commands";
import type { Numbered } from "./types";

export interface EngineClient extends Operations {
  /** Every engine event from now on, numbered, in order, and the host's marks after them.
   * Resolves once listening, with a function that stops it. */
  subscribe(onEvent: (event: Numbered) => void, onMark?: (mark: Mark) => void): Promise<() => void>;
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
    ...operations(t),
    subscribe: (onEvent, onMark) => t.listen<Numbered | Mark>(engineEvent, (p) => ("event" in p ? onEvent(p) : onMark?.(p))),
  };
}
