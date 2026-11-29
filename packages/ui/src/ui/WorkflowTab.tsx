import { useEffect, useState } from "react";

import type { ThreadView, Workflow, WorkflowDocument, WorkflowId } from "../engine/types";
import { sourceName, withoutFrontMatter, workflowInUse } from "../state/selectors";
import { describe, useStore, useStoreHandle } from "../state/store";
import { Markdown } from "./conversation/Markdown";

/** The workflow to show: the one opened to read, if it is one of the project's, or else the thread's in use. */
export function shownWorkflow(view: ThreadView | undefined, workflows: Workflow[] | undefined, opened: WorkflowId | null): Workflow | undefined {
  return (opened ? workflows?.find((w) => w.id === opened) : undefined) ?? workflowInUse(view, workflows);
}

/** A workflow's name, summary and source, and its instructions, all from one read: read again each
 * time `readSeq` changes, the ones read before shown until then. */
export function WorkflowTab({ workflow, readSeq }: { workflow: Workflow | undefined; readSeq?: number }) {
  const store = useStoreHandle();
  const project = useStore((s) => s.project);
  const id = workflow?.id;
  const [read, setRead] = useState<{ id: WorkflowId; doc: WorkflowDocument } | { id: WorkflowId; error: string } | null>(null);

  useEffect(() => {
    if (!id || !project) return;
    let current = true;
    store.engine.readWorkflow(project, id).then(
      (doc) => current && setRead({ id, doc }),
      (e) => current && setRead({ id, error: describe(e) }),
    );
    return () => {
      current = false;
    };
  }, [store, project, id, readSeq]);

  if (!workflow) return <p className="panel-empty">No workflow in this thread</p>;
  const shown = read?.id === workflow.id ? read : null;
  // As read with its text; as listed until then, or when it could not be read.
  const about = shown && "doc" in shown ? shown.doc.workflow : workflow;
  return (
    <div className="panel-workflow">
      <div className={`panel-workflow-source ${about.source === "project" ? "is-project" : ""}`}>{sourceName(about.source)}</div>
      <h2>{about.name}</h2>
      <p>{about.summary}</p>
      <div className="mono faint panel-workflow-path">{about.path}</div>
      {shown && "error" in shown && <p className="panel-workflow-error">{shown.error}</p>}
      {shown && "doc" in shown && <Markdown text={withoutFrontMatter(shown.doc.body)} />}
    </div>
  );
}
