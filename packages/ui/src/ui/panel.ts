// The side panel's state, shared so a file change in the conversation can open
// it. Absent when the application shows no side panel.
import { createContext, useContext, useMemo, useRef, useState, useSyncExternalStore } from "react";

import type { WorkflowId } from "../engine/types";
import { StoreContext } from "../state/store";

/** A tab of the side panel: the standard ones are `changes`, `workflow` and `preview`. */
export type PanelTab = string;

export interface Panel {
  open: boolean;
  tab: PanelTab;
  /** The file chosen in Changes or shown in Preview. */
  file: string | null;
  /** The workflow opened to read in the Workflow tab, for the thread (or project) in view;
   * unset, the thread's workflow in use. */
  workflow?: WorkflowId | null;
  /** The thread (or project) `workflow` was opened for, when known: the Workflow tab shows it only
   * while that one is in view. */
  workflowScope?: string | null;
  /** Counts each time a workflow is opened to read, so opening the same one again reads it again. */
  workflowRead?: number;
}

export interface PanelControl {
  panel: Panel;
  show(tab: PanelTab, file?: string | null): void;
  /** Opens the Workflow tab on `workflow`, for `scope` (the thread, or project, in view); null goes
   * back to the thread's workflow in use, the panel left as it is. Absent when the panel has no
   * Workflow tab. */
  showWorkflow?(workflow: WorkflowId | null, scope?: string | null): void;
  toggle(): void;
}

export const PanelContext = createContext<PanelControl | null>(null);

/** The side panel, or null when there is none. */
export const usePanel = () => useContext(PanelContext);

const unsubscribed = () => () => {};

/** The thread (or project) in view, or undefined outside an `EngineProvider`. */
function useInView(): string | null | undefined {
  const store = useContext(StoreContext);
  return useSyncExternalStore(store?.subscribe ?? unsubscribed, () => (store ? (store.get().thread ?? store.get().project) : undefined));
}

/** Opens a workflow to read in the side panel, for the thread (or project) in view, or null when the
 * panel cannot show one. */
export function useWorkflowReader(): ((workflow: WorkflowId) => void) | null {
  const panel = usePanel();
  const inView = useInView();
  if (typeof panel?.showWorkflow !== "function") return null;
  return (workflow) => panel.showWorkflow?.(workflow, inView);
}

export interface PanelOptions {
  /** Whether the panel has a Workflow tab, as the standard tabs do; without one, `showWorkflow` is
   * absent. Set by default. */
  workflowTab?: boolean;
}

/** Side panel state for a layout to provide through `PanelContext`. A workflow opened to read is
 * for the thread (or project) in view when it was opened, and is let go when another is selected. */
export function usePanelState(initial?: PanelTab, { workflowTab = true }: PanelOptions = {}): PanelControl {
  const store = useContext(StoreContext);
  // Inside an `EngineProvider` the panel knows what is in view; above one, the scope it is given.
  const inView = useInView();
  const [panel, setPanel] = useState<Omit<Panel, "workflow" | "workflowScope" | "workflowRead">>({ open: !!initial, tab: initial ?? "changes", file: null });
  const [opened, setOpened] = useState<{ in: string | null | undefined; workflow: WorkflowId; read: number } | null>(null);
  const reads = useRef(0);
  const kept = opened && (!store || opened.in === inView) ? opened : null;
  if (opened && !kept) setOpened(null);
  return useMemo(() => {
    const control: PanelControl = {
      panel: {
        ...panel,
        workflow: kept?.workflow ?? null,
        ...(kept && kept.in !== undefined ? { workflowScope: kept.in } : {}),
        workflowRead: kept?.read,
      },
      show: (tab: PanelTab, file: string | null = null) => setPanel((p) => ({ ...p, open: true, tab, file })),
      toggle: () => setPanel((p) => ({ ...p, open: !p.open })),
    };
    if (workflowTab) {
      control.showWorkflow = (next: WorkflowId | null, scope?: string | null) => {
        setOpened(next ? { in: store ? inView : scope, workflow: next, read: ++reads.current } : null);
        if (next) setPanel((p) => ({ ...p, open: true, tab: "workflow" }));
      };
    }
    return control;
  }, [panel, kept, store, inView, workflowTab]);
}
