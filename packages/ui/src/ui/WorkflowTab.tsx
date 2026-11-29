import { useEffect, useState } from "react";

import type { ThreadView, Workflow, WorkflowId } from "../engine/types";
import { sourceName, withoutFrontMatter, workflowInUse } from "../state/selectors";
import { describe, useStore, useStoreHandle } from "../state/store";
import { Markdown } from "./conversation/Markdown";

/** The workflow to show: the one opened to read, if it is one of the project's, or else the thread's in use. */
export function shownWorkflow(view: ThreadView | undefined, workflows: Workflow[] | undefined, opened: WorkflowId | null): Workflow | undefined {
  return (opened ? workflows?.find((w) => w.id === opened) : undefined) ?? workflowInUse(view, workflows);
}

/** A workflow's name, summary and source, and its instructions: read again each time `readSeq`
 * changes, the ones read before shown until then. */
export function WorkflowTab({ workflow, readSeq }: { workflow: Workflow | undefined; readSeq?: number }) {
  const store = useStoreHandle();
  const project = useStore((s) => s.project);
  const id = workflow?.id;
  const [read, setRead] = useState<{ id: WorkflowId; text: string } | { id: WorkflowId; error: string } | null>(null);

  useEffect(() => {
    if (!id || !project) return;
    let current = true;
    store.engine.readWorkflow(project, id).then(
      (text) => current && setRead({ id, text: withoutFrontMatter(text) }),
      (e) => current && setRead({ id, error: describe(e) }),
    );
    return () => {
      current = false;
    };
  }, [store, project, id, readSeq]);

  if (!workflow) return <p className="panel-empty">No workflow in this thread</p>;
  const shown = read?.id === workflow.id ? read : null;
  return (
    <div className="panel-workflow">
      <div className={`panel-workflow-source ${workflow.source === "project" ? "is-project" : ""}`}>{sourceName(workflow.source)}</div>
      <h2>{workflow.name}</h2>
      <p>{workflow.summary}</p>
      <div className="mono faint panel-workflow-path">{workflow.path}</div>
      {shown && "error" in shown && <p className="panel-workflow-error">{shown.error}</p>}
      {shown && "text" in shown && <Markdown text={shown.text} />}
    </div>
  );
}
