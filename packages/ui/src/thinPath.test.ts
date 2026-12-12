// The thin end-to-end path's interface stage (MOD-05): the real store reduces
// one recorded turn from the engine's numbered events. The data is the one the
// engine and the Tauri adapter produced in this run when `THIN_PATH_DATA` holds
// it (`.github/scripts/thin-path.mjs --stage all`), else the engine's committed
// `text_turn` data.
import { describe, expect, it } from "vitest";

import type { Mark } from "./engine/client";
import type { Numbered, ThreadView } from "./engine/types";
import { applyEvent, type Model } from "./state/reduce";
import { Store } from "./state/store";
import { testHost } from "./testing/render";
import { engineData, ReplayTransport, type EngineData } from "./testing/replay";

const given: string | undefined = import.meta.env.THIN_PATH_DATA;
type Frame = Numbered | Mark;
type Replay = Pick<EngineData, "before" | "after"> & EngineData["reads"][number] & { frames: Frame[] };
const ipc: Replay | undefined = given && JSON.parse(given);
const data: EngineData = ipc
  ? {
      before: ipc.before,
      after: ipc.after,
      events: ipc.frames.flatMap((frame) => "event" in frame ? [frame.event] : []),
      reads: [{ afterEvents: ipc.afterEvents, view: ipc.view }],
      workflows: [],
      instructions: {},
    }
  : engineData("text_turn");

// ReplayTransport advances the read cursor. On the full path deliver the
// adapter's actual sequence numbers and marks to the client's subscriber.
class ThinPath extends ReplayTransport {
  override async listen<T>(event: string, handler: (payload: T) => void) {
    if (!ipc) return super.listen(event, handler);
    const { frames } = ipc;
    let at = 0;
    return super.listen<Numbered>(event, (next) => {
      const frame = frames[at++];
      expect(frame).toEqual(next);
      handler(frame as T);
      while (at < frames.length && "last" in frames[at]) handler(frames[at++] as T);
    });
  }
}

const expected = ipc
  ? ["userMessage: STUB[check] check the estimate", "toolCall", "agentMessage: Done: The estimate of 120 checks out."]
  : ["userMessage: STUB[hello] go", "agentMessage: Hello from the stub."];

const said = (view: ThreadView) =>
  view.turns.map((t) => ({
    state: t.state.state,
    items: t.items.map((i) => (i.body.kind === "agentMessage" || i.body.kind === "userMessage" ? `${i.body.kind}: ${i.body.text}` : i.body.kind)),
  }));

const ticks = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};

describe("the thin path's interface stage", () => {
  it("reduces the recorded turn to a completed thread with the agent's reply", async () => {
    const engine = new ThinPath(data);
    const store = new Store(engine.client, testHost);
    await store.start();
    const started = engine.play((e) => e.type === "thread");
    if (started?.type !== "thread") throw new Error("the data starts no thread");
    const thread = started.thread.id;
    await store.selectThread(thread);
    engine.play();
    await ticks();
    const state = store.get();
    store.dispose();

    expect(state.error).toBeNull();
    expect(engine.done).toBe(true);
    // Every event applied in order, to the last number.
    expect(state.model!.snapshot.seq).toBe(data.before.seq + data.events.length);
    expect(state.model!.snapshot.threads.find((t) => t.id === thread)?.status).toEqual({ state: "idle" });
    const turns = state.model!.views[thread].turns;
    expect(turns).toHaveLength(1);
    expect(turns[0].state.state).toBe("completed");
    if (ipc) {
      expect(ipc.frames.at(-1)).toEqual({ last: ipc.after.seq });
      expect(turns[0].items[1].body).toMatchObject({
        kind: "toolCall", server: "estimate", tool: "check_estimate",
        status: "completed", result: "The estimate of 120 checks out.",
      });
    }
    expect(said(state.model!.views[thread])).toEqual([{ state: "completed", items: expected }]);
  });

  it("reduces every numbered event, with no read, to the turn the engine read", () => {
    let model: Model = { snapshot: data.before, views: {} };
    data.events.forEach((event, i) => {
      const seq = data.before.seq + i + 1;
      if (event.type === "thread" && !model.views[event.thread.id]) {
        model = { ...model, views: { ...model.views, [event.thread.id]: { summary: event.thread, turns: [], seq: seq - 1 } } };
      }
      model = applyEvent(model, event, seq);
    });
    const read = data.reads[0].view;
    expect(model.snapshot.seq).toBe(data.before.seq + data.events.length);
    expect(said(model.views[read.summary.id])).toEqual([{ state: "completed", items: expected }]);
    expect(said(model.views[read.summary.id])).toEqual(said(read));
  });
});
