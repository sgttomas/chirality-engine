import { describe, expect, it } from "vitest";

import { createEngineClient } from "../engine/client";
import { testHost } from "../testing/render";
import { engineData } from "../testing/replay";
import { applyEvent, type Model } from "./reduce";
import { Store } from "./store";
import { Wire, tick } from "./store.test-helpers";

describe.each(["claudeCode", "antigravity"])("%s queued sends", (harness) => {
  const { before, events, after } = engineData(`${harness}_queued_send`);
  const [first, second] = events.filter((event) => event.type === "queued");

  it("keeps each message until its own removal and takes sent items only from the turn", () => {
    let model: Model = { snapshot: before, views: {} };
    const waiting = [];
    const thread = first.queued.thread;
    for (const event of events) {
      if (event.type === "thread" && event.thread.id === thread && !model.views[thread]) {
        model.views[thread] = { summary: event.thread, turns: [], seq: model.snapshot.seq };
      }
      const previous = model.views;
      model = applyEvent(model, event, model.snapshot.seq + 1);
      if (event.type === "queued" || event.type === "dequeued") {
        waiting.push(model.snapshot.queued);
        expect(model.views).toBe(previous);
      }
    }
    expect(waiting).toEqual([[first.queued], [first.queued, second.queued], [second.queued], undefined]);
    expect(model.snapshot).not.toHaveProperty("queued");
    const sent = model.views[thread].turns.flatMap((turn) => turn.items.flatMap(({ body }) => body.kind === "userMessage" ? [body.text] : []));
    expect(sent.slice(1)).toEqual([first.queued.message.text, second.queued.message.text]);
  });

  it("orders held events by delivery id and never duplicates an entry already in a snapshot", () => {
    const later = applyEvent({ snapshot: before, views: {} }, second);
    const both = applyEvent(later, first);
    expect(later.snapshot.queued).toEqual([second.queued]);
    expect(applyEvent(both, first).snapshot.queued).toEqual([first.queued, second.queued]);
  });

  it("recovers missed removals from the engine snapshot and ignores late events after reconnect", async () => {
    let snapshot = before;
    const wire = new Wire(async (command) => command === "snapshot" ? snapshot : []);
    const store = new Store(createEngineClient(wire), testHost);
    await store.start();
    const through = events.indexOf(second) + 1;
    events.slice(0, through).forEach((event, i) => wire.emit(before.seq + i + 1, event));
    expect(store.get().model!.snapshot.queued).toEqual([first.queued, second.queued]);
    snapshot = after;
    wire.mark(after.seq);
    await tick();
    expect(store.get().model!.snapshot).toEqual(after);
    store.dispose();
    await store.start();
    wire.emit(before.seq + through, second);
    expect(store.get().model!.snapshot).not.toHaveProperty("queued");
    store.dispose();
  });
});
