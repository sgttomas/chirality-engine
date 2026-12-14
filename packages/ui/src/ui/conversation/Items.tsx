import type { Item, PlanStep, ThreadId, Workflow } from "../../engine/types";
import { completedFileDiffs, nameOf, shortPath } from "../../state/selectors";
import { useProjectRoot, useStore } from "../../state/store";
import { Diff, DiffStat, PatchPath } from "../Diff";
import { Icon } from "../Icon";
import { usePanel } from "../panel";
import { workLine, workSummary } from "./group";
import { Markdown } from "./Markdown";
import { ThreadChips } from "./ThreadChips";
import "../styles/base.css";

/** The workflow a message picked. */
export function WorkflowChip({ workflow, workflows }: { workflow: string; workflows: Workflow[] }) {
  const picked = workflows.find((w) => w.id === workflow);
  return (
    <span className="chip chip--workflow" title={workflow}>
      <Icon name="book" /> {picked?.name ?? workflow.split("/").at(-2) ?? workflow}
    </span>
  );
}

export function UserMessage({ item, workflows }: { item: Item; workflows: Workflow[] }) {
  const root = useProjectRoot();
  if (item.body.kind !== "userMessage") return null;
  const { text, attachments, workflow, threads } = item.body;
  return (
    <div className="msg-user">
      {(workflow || attachments.length > 0 || threads.length > 0) && (
        <div className="chips">
          {workflow && <WorkflowChip workflow={workflow} workflows={workflows} />}
          <ThreadChips threads={threads} />
          {attachments.map((a) => (
            <span key={a.path} className="chip" title={shortPath(a.path, root)}>
              <Icon name={a.kind === "image" ? "file" : "paperclip"} /> {a.path.split("/").pop()}
            </span>
          ))}
        </div>
      )}
      <div className="msg-user-text">{text}</div>
    </div>
  );
}

export function AgentMessage({ text }: { text: string }) {
  return <div className="msg-agent">{text ? <Markdown text={text} /> : <span className="cursor" />}</div>;
}

/** Reasoning and tool activity, folded; open while it runs if the person opens it. */
export function Work({ items, live }: { items: Item[]; live: boolean }) {
  const name = useThreadNames();
  const last = items[items.length - 1];
  return (
    <details className={`work ${live ? "work--live" : ""} ${live && last.body.kind === "command" ? "work--command" : ""}`}>
      <summary>
        <span className="work-summary">{live ? workLine(last, name) : workSummary(items)}</span>
      </summary>
      <ul className="work-list">
        {items.map((item) => (
          <WorkItem key={item.id} item={item} name={name} />
        ))}
      </ul>
    </details>
  );
}

/** A thread's name from the snapshot, for the work done with it. */
function useThreadNames(): (id: ThreadId | null) => string {
  const threads = useStore((s) => s.model!.snapshot.threads);
  return (id) => {
    const thread = id ? threads.find((t) => t.id === id) : undefined;
    return thread ? nameOf(thread) : "a thread";
  };
}

function WorkItem({ item, name }: { item: Item; name: (id: ThreadId | null) => string }) {
  const b = item.body;
  switch (b.kind) {
    case "reasoning":
      return <li className="work-reasoning">{b.summary}</li>;
    case "command":
      return (
        <li className="work-command">
          <div className="work-command-line">
            <Icon name="terminal" />
            <code>{b.command}</code>
            {b.exitCode !== null && b.exitCode !== 0 && <span className="work-exit">exit {b.exitCode}</span>}
          </div>
          {b.output && <pre className="work-output">{b.output}</pre>}
        </li>
      );
    case "toolCall":
      return (
        <li className="work-command">
          <div className="work-command-line">
            <code>{workLine(item)}</code>
            {b.status === "failed" && <span className="work-exit">failed</span>}
          </div>
          {b.result && <pre className="work-output">{b.result}</pre>}
          {b.images.map((src, i) => (
            <img key={i} className="work-image" src={src} alt="" />
          ))}
        </li>
      );
    case "webSearch":
    case "threadTool":
      return <li className="work-reasoning">{workLine(item, name)}</li>;
    case "subagentTool":
      return (
        <li className="work-reasoning">
          {workLine(item)}
          {b.prompt && (
            <details className="work-prompt">
              <summary>Asked</summary>
              <pre className="work-output">{b.prompt}</pre>
            </details>
          )}
        </li>
      );
    default:
      return null;
  }
}

export function Plan({ steps }: { steps: PlanStep[] }) {
  const done = steps.filter((s) => s.status === "completed").length;
  return (
    <div className="plan">
      <div className="plan-head">
        Plan <span className="faint">{done}/{steps.length}</span>
      </div>
      <ol className="plan-steps">
        {steps.map((step, i) => (
          <li key={i} className={`plan-step plan-step--${step.status}`}>
            <span className="plan-box">{step.status === "completed" && <Icon name="check" />}</span>
            {step.text}
          </li>
        ))}
      </ol>
    </div>
  );
}

const patchOutcomes = { running: "Proposed", declined: "Declined", failed: "Failed", unknown: "Outcome unknown" } as const;

export function FileChange({ item }: { item: Item }) {
  const panel = usePanel();
  const root = useProjectRoot();
  if (item.body.kind !== "fileChange") return null;
  const { files, status } = item.body;
  const canOpen = panel && completedFileDiffs(item).length > 0;
  const outcome = item.done ? status ?? "unknown" : "running";
  return (
    <div className="change">
      {files.map((file) => {
        const head = (
          <>
            <Icon name="file" />
            <span className="change-path"><PatchPath file={file} root={root} /></span>
            {outcome !== "completed" && <span className="change-outcome" data-status={outcome}>{patchOutcomes[outcome]}</span>}
            <DiffStat diff={file.diff} operation={file.operation ?? null} />
          </>
        );
        return (
          <div key={file.path} className="change-file">
            {canOpen ? (
              <button className="change-head" onClick={() => panel.show("changes", file.path)}>
                {head}
              </button>
            ) : (
              <div className="change-head">{head}</div>
            )}
            <Diff diff={file.diff} operation={file.operation ?? null} limit={canOpen ? 8 : undefined} />
          </div>
        );
      })}
    </div>
  );
}

export function ErrorItem({ message }: { message: string }) {
  return <div className="msg-error">{message}</div>;
}
