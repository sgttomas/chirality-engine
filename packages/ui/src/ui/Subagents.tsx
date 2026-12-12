// Subagents: under their parent in the thread list, where the agent delegated in its
// conversation, whose request waits on the person, and what the person can do in one.
import { useState, type ReactNode } from "react";

import type { Item, ThreadSummary } from "../engine/types";
import { supports } from "../state/harness";
import { isRunning, markLabel, markOf, nameOf, pendingFor, strongestMark, subtreeOf } from "../state/selectors";
import { useOpenThread, useStore, useStoreHandle } from "../state/store";
import { Approval } from "./composer/Approval";
import { Question } from "./composer/Question";
import { Icon } from "./Icon";

/** A thread's subagents, folded unless one runs, waits on the person, or is selected. Folded or
 * unfolded by hand, they stay so until one starts running or waits again; one waiting on the person,
 * selected, or `found` by a search is always shown. */
export function SubagentGroup(props: { parent: ThreadSummary; depth: number; found?: Set<string>; row(thread: ThreadSummary, depth: number): ReactNode }) {
  const { parent, depth, row } = props;
  const threads = useStore((s) => s.model!.snapshot.threads);
  const selected = useStore((s) => s.thread);
  const [chosen, setChosen] = useState<boolean | null>(null);
  const rows = subtreeOf(threads, parent.id);
  const shown = rows.some((r) => markOf(r.thread) === "waiting" || r.thread.id === selected || props.found?.has(r.thread.id));
  const busy = shown || rows.some((r) => markOf(r.thread) === "running");
  const [wasBusy, setWasBusy] = useState(busy);
  if (busy !== wasBusy) {
    setWasBusy(busy);
    if (busy) setChosen(null);
  }
  if (!rows.length) return null;
  const open = shown || (chosen ?? busy);
  const mark = strongestMark(rows.map((r) => r.thread));
  return (
    <>
      <li>
        <button className="nav-subagents" aria-expanded={open} style={{ paddingLeft: 26 + depth * 14 }} onClick={() => setChosen(!open)}>
          <Icon name={open ? "chevronDown" : "chevronRight"} />
          <span className="nav-thread-title">{rows.length === 1 ? "1 subagent" : `${rows.length} subagents`}</span>
          {!open && mark && mark !== "finished" && <span className={`mark mark--${mark}`} title={markLabel[mark]} aria-label={markLabel[mark]} />}
        </button>
      </li>
      {open && rows.map((r) => row(r.thread, depth + 1 + r.depth))}
    </>
  );
}

/** Where the agent started, messaged or stopped a subagent, or one finished; opens it. */
export function Delegation({ item }: { item: Item }) {
  const openThread = useOpenThread();
  const body = item.body.kind === "subagent" ? item.body : null;
  const child = useStore((s) => s.model!.snapshot.threads.find((t) => t.id === body?.thread));
  if (!body) return null;
  const name = child ? nameOf(child) : (body.path.split("/").filter(Boolean).at(-1) ?? body.path);
  const said = { started: `Started ${name}`, messaged: `Messaged ${name}`, interrupted: `Stopped ${name}`, finished: `${name} finished` }[body.activity];
  const mark = child && body.activity === "started" ? markOf(child) : null;
  return (
    <button className="delegation" disabled={!child} title={body.path} onClick={() => child && openThread(child.id)}>
      <Icon name="subagent" />
      <span className="delegation-text">{said}</span>
      {mark && <span className={`mark mark--${mark}`} title={markLabel[mark]} aria-label={markLabel[mark]} />}
    </button>
  );
}

/** In a subagent's conversation, in place of the composer (Codex takes no message from the person
 * for one): what waits on the person, and Stop while it runs. */
export function SubagentControls() {
  const store = useStoreHandle();
  const thread = useStore((s) => s.thread)!;
  const pending = useStore((s) => pendingFor(s.model!.snapshot, s.thread));
  const running = useStore((s) => {
    const view = s.model!.views[thread];
    return isRunning(view) && supports(s.model!.snapshot, view.summary.harness, "stop");
  });
  if (!pending && !running) return null;
  return (
    <div className="composer-area">
      {(pending?.request.kind === "question" || pending?.request.kind === "form") ? <Question key={pending.id} pending={pending} /> : pending ? <Approval key={pending.id} pending={pending} /> : null}
      {running && (
        <div className="composer composer--subagent">
          <span className="composer-spacer" />
          <button className="send send--stop" aria-label="Stop" title="Stop" onClick={() => store.attempt(() => store.engine.interrupt(thread))}>
            <Icon name="stop" />
          </button>
        </div>
      )}
    </div>
  );
}
