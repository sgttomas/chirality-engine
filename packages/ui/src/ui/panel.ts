// The side panel's state, shared so a file change in the conversation can open
// it. Absent when the application shows no side panel.
import { createContext, useContext, useMemo, useState, useSyncExternalStore } from "react";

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
}

export interface PanelControl {
  panel: Panel;
  show(tab: PanelTab, file?: string | null): void;
  /** Opens the Workflow tab on `workflow`; null goes back to the thread's workflow in use, the panel
   * left as it is. Absent when the panel has no Workflow tab. */
  showWorkflow?(workflow: WorkflowId | null): void;
  toggle(): void;
}

export const PanelContext = createContext<PanelControl | null>(null);

/** The side panel, or null when there is none. */
export const usePanel = () => useContext(PanelContext);

/** Opens a workflow to read in the side panel, or null when the panel cannot show one. */
export function useWorkflowReader(): ((workflow: WorkflowId) => void) | null {
  const panel = usePanel();
  if (typeof panel?.showWorkflow !== "function") return null;
  return (workflow) => panel.showWorkflow?.(workflow);
}

const unsubscribed = () => () => {};

/** Side panel state for a layout to provide through `PanelContext`. A workflow opened to read is
 * for the thread (or project) in view when it was opened, and is let go when another is selected. */
export function usePanelState(initial?: PanelTab): PanelControl {
  const store = useContext(StoreContext);
  const selected = useSyncExternalStore(store?.subscribe ?? unsubscribed, () => (store ? (store.get().thread ?? store.get().project) : null));
  const [panel, setPanel] = useState<Omit<Panel, "workflow">>({ open: !!initial, tab: initial ?? "changes", file: null });
  const [opened, setOpened] = useState<{ in: string | null; workflow: WorkflowId } | null>(null);
  const workflow = opened?.in === selected ? opened.workflow : null;
  if (opened && !workflow) setOpened(null);
  return useMemo(
    () => ({
      panel: { ...panel, workflow },
      show: (tab: PanelTab, file: string | null = null) => setPanel((p) => ({ ...p, open: true, tab, file })),
      showWorkflow: (next: WorkflowId | null) => {
        setOpened(next ? { in: selected, workflow: next } : null);
        if (next) setPanel((p) => ({ ...p, open: true, tab: "workflow" }));
      },
      toggle: () => setPanel((p) => ({ ...p, open: !p.open })),
    }),
    [panel, workflow, selected],
  );
}
