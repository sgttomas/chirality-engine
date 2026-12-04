// The thin end-to-end path's interface stage (MOD-05): the real store reduces
// one recorded turn from the engine's numbered events. The data is the one the
// engine and the Tauri adapter produced in this run when `THIN_PATH_DATA` holds
// it (`.github/scripts/thin-path.mjs --stage all`), else the engine's committed
// `text_turn` data.
import { describe, expect, it } from "vitest";

import type { ThreadView } from "./engine/types";
import { applyEvent, type Model } from "./state/reduce";
import { Store } from "./state/store";
import { testHost } from "./testing/render";
import { engineData, ReplayTransport, type EngineData } from "./testing/replay";

const given: string | undefined = import.meta.env.THIN_PATH_DATA;
const data: EngineData = given ? JSON.parse(given) : engineData("text_turn");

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
    const engine = new ReplayTransport(data);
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
    expect(said(state.model!.views[thread])).toEqual([{ state: "completed", items: ["userMessage: STUB[hello] go", "agentMessage: Hello from the stub."] }]);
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
    expect(said(model.views[read.summary.id])).toEqual([{ state: "completed", items: ["userMessage: STUB[hello] go", "agentMessage: Hello from the stub."] }]);
    expect(said(model.views[read.summary.id])).toEqual(said(read));
  });
});
