import { Fragment, useContext, useState, type ReactNode } from "react";

import type { Item, ItemBody, ThreadId, Turn, Workflow } from "../../engine/types";
import { supports } from "../../state/harness";
import { useOpenThread, useStore, useStoreHandle } from "../../state/store";
import { Icon } from "../Icon";
import { blocksOf } from "./group";
import { ItemView } from "./itemView";
import { FromThread, ThreadToolItem } from "../Assignments";
import { Delegation } from "../Subagents";
import { AgentMessage, ErrorItem, FileChange, Plan, UserMessage, Work } from "./Items";

export function TurnView(props: { thread: ThreadId; turn: Turn; workflows: Workflow[]; canAct: boolean }) {
  const { thread, turn, workflows, canAct } = props;
  const store = useStoreHandle();
  const openThread = useOpenThread();
  const harness = useStore((s) => s.model!.snapshot.threads.find((t) => t.id === thread)?.harness);
  const canFork = useStore((s) => harness && supports(s.model!.snapshot, harness, "fork"));
  const canRevert = useStore((s) => harness && supports(s.model!.snapshot, harness, "revert"));
  const [confirmRevert, setConfirmRevert] = useState(false);
  const running = turn.state.state === "running";
  const fork = async () => {
    const id = await store.attempt(() => store.engine.fork(thread, turn.id));
    if (id) await openThread(id);
  };
  const revert = async () => {
    setConfirmRevert(false);
    const reverted = await store.attempt(async () => {
      await store.engine.revert(thread, turn.id);
      return true;
    });
    if (reverted) await store.reload(thread);
  };

  return (
    <section className="turn" data-state={turn.state.state}>
      <TurnItems thread={thread} items={turn.items} workflows={workflows} running={running} />
      {turn.state.state === "interrupted" && <div className="turn-note">Stopped</div>}
      {turn.state.state === "failed" && <ErrorItem message={turn.state.message} />}
      {!running && canAct && (canFork || canRevert) && (
        <div className="turn-actions">
          {confirmRevert ? (
            <>
              <span className="turn-confirm">Remove this turn and the ones after it? Files stay as they are.</span>
              <button className="quiet" onClick={revert}>
                Remove
              </button>
              <button className="quiet" onClick={() => setConfirmRevert(false)}>
                Keep
              </button>
            </>
          ) : (
            <>
              {canFork && <button className="quiet" onClick={fork} title="A new thread from here">
                <Icon name="fork" /> Fork
              </button>}
              {canRevert && <button className="quiet" onClick={() => setConfirmRevert(true)} title="Remove this turn and the ones after it">
                <Icon name="undo" /> Revert
              </button>}
            </>
          )}
        </div>
      )}
    </section>
  );
}

function TurnItems({ thread, items, workflows, running }: { thread: ThreadId; items: Item[]; workflows: Workflow[]; running: boolean }) {
  const view = useContext(ItemView);
  const blocks = blocksOf(items, view ? items.map((item) => view(item)) : []);
  const last = blocks.at(-1);
  const working = running && last?.kind !== "work" && last?.item.done !== false;
  return (
    <>
      {blocks.map((block, i) =>
        block.kind === "work" ? (
          <Work key={`work:${block.items[0].id}`} items={block.items} live={running && i === blocks.length - 1} />
        ) : (
          <Fragment key={`item:${block.item.id}`}>{block.kind === "view" ? block.node : standardView(thread, block.item, workflows)}</Fragment>
        ),
      )}
      {working && (
        <div className="working">
          <span className="mark mark--running" /> Working
        </div>
      )}
    </>
  );
}

const statuses = { running: "Running", stopped: "Stopped", failed: "Failed", completed: "Completed" };

function NativeSubagent({ thread, agent, workflows }: { thread: ThreadId; agent: Extract<ItemBody, { kind: "nativeSubagent" }>; workflows: Workflow[] }) {
  const store = useStoreHandle();
  const canStop = useStore((s) => {
    const snapshot = s.model!.snapshot;
    const parent = snapshot.threads.find((t) => t.id === thread);
    return parent && supports(snapshot, parent.harness, "stopSubagent");
  });
  const running = agent.status === "running";
  const last = agent.items.at(-1)?.body;
  const repeated = last?.kind === "agentMessage" && last.text === agent.result;
  return (
    <section className="native-subagent" aria-label={agent.task}>
      <header>
        <Icon name="subagent" />
        <strong>{agent.task}</strong>
        <span className="faint">{statuses[agent.status]}</span>
        {running && canStop && (
          <button className="quiet" aria-label="Stop subagent" onClick={() => store.attempt(() => store.engine.stopSubagent(thread, agent.id))}>
            Stop
          </button>
        )}
      </header>
      {agent.omitted > 0 && <div className="faint">Earlier items omitted: {agent.omitted}</div>}
      <TurnItems thread={thread} items={agent.items} workflows={workflows} running={running && agent.items.length > 0} />
      {agent.result && !repeated && <AgentMessage text={agent.result} />}
    </section>
  );
}

/** An item as the standard layout shows it. */
function standardView(thread: ThreadId, item: Item, workflows: Workflow[]): ReactNode {
  switch (item.body.kind) {
    case "userMessage":
      return item.body.from ? <FromThread item={item} workflows={workflows} /> : <UserMessage item={item} workflows={workflows} />;
    case "agentMessage":
      return <AgentMessage text={item.body.text} />;
    case "plan":
      return <Plan steps={item.body.steps} />;
    case "fileChange":
      return <FileChange item={item} />;
    case "subagent":
      return <Delegation item={item} />;
    case "nativeSubagent":
      return <NativeSubagent thread={thread} agent={item.body} workflows={workflows} />;
    case "threadTool":
      return <ThreadToolItem item={item} />;
    case "error":
      return <ErrorItem message={item.body.message} />;
    default:
      return null;
  }
}
