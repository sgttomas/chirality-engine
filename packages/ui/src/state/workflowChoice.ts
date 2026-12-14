import type { ThreadView, Workflow, WorkflowId } from "../engine/types";

/** The most recent pick survives a change to the project's list. Only its exact ID can supply a current document. */
export function workflowChoice(view: ThreadView | undefined, workflows: Workflow[] | undefined): { id: WorkflowId; listed: Workflow | undefined } | undefined {
  if (!view) return undefined;
  for (const turn of [...view.turns].reverse()) {
    for (const { body } of [...turn.items].reverse()) {
      if (body.kind === "userMessage" && body.workflow) {
        const id = body.workflow;
        return { id, listed: workflows?.find((w) => w.id === id) };
      }
    }
  }
  return undefined;
}
