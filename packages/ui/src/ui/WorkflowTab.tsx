import { useEffect, useState } from "react";

import type { ThreadView, Workflow, WorkflowDocument, WorkflowId } from "../engine/types";
import { sourceName, withoutFrontMatter } from "../state/selectors";
import { describe, useStore, useStoreHandle } from "../state/store";
import { workflowChoice } from "../state/workflowChoice";
import { Markdown } from "./conversation/Markdown";

type Selection = Workflow | WorkflowId | undefined;

export function shownWorkflow(view: ThreadView | undefined, workflows: Workflow[] | undefined, opened: WorkflowId | null): Selection {
  const explicit = opened && workflows?.find((w) => w.id === opened);
  if (explicit) return explicit;
  const choice = workflowChoice(view, workflows);
  return choice?.listed ?? choice?.id;
}

export function WorkflowTab({ workflow, readSeq }: { workflow: Selection; readSeq?: number }) {
  if (!workflow) return <p className="panel-empty">No workflow in this thread</p>;
  if (typeof workflow === "string") {
    return (
      <div className="panel-workflow">
        <div className="mono panel-workflow-path">{workflow}</div>
      </div>
    );
  }
  return <Instructions key={workflow.id} workflow={workflow} readSeq={readSeq} />;
}

function Instructions({ workflow, readSeq }: { workflow: Workflow; readSeq?: number }) {
  const store = useStoreHandle();
  const project = useStore((s) => s.project);
  const id = workflow.id;
  const [read, setRead] = useState<{ doc: WorkflowDocument } | { error: string } | null>(null);

  useEffect(() => {
    if (!project) return;
    let current = true;
    store.engine.readWorkflow(project, id).then(
      (doc) => current && setRead({ doc }),
      (e) => current && setRead({ error: describe(e) }),
    );
    return () => {
      current = false;
    };
  }, [store, project, id, readSeq]);

  // As read with its text; as listed until then, or when it could not be read.
  const about = read && "doc" in read ? read.doc.workflow : workflow;
  return (
    <div className="panel-workflow">
      <div className={`panel-workflow-source ${about.source === "project" ? "is-project" : ""}`}>{sourceName(about.source)}</div>
      <h2>{about.name}</h2>
      <p>{about.summary}</p>
      <div className="mono faint panel-workflow-path">{about.path}</div>
      {read && "error" in read && <p className="panel-workflow-error">{read.error}</p>}
      {read && "doc" in read && <Markdown text={withoutFrontMatter(read.doc.body)} />}
    </div>
  );
}
