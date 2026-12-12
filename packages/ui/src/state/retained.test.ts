import { expect, it } from "vitest";

import { createEngineClient } from "../engine/client";
import { testHost } from "../testing/render";
import { Store } from "./store";
import { Wire, snapshot, summary, tick } from "./store.test-helpers";

it("refreshes the selection and every mounted thread after a gap until its last view unmounts", async () => {
  const threads = [summary, { ...summary, id: "other", unread: true }];
  let seq = 0;
  const reads: string[] = [];
  const wire = new Wire(async (command, args) => {
    if (command === "snapshot") return snapshot(seq, { threads });
    if (command === "read_thread") {
      const thread = threads.find((t) => t.id === args?.thread)!;
      reads.push(thread.id);
      return { summary: thread, seq, turns: [] };
    }
    return [];
  });
  const store = new Store(createEngineClient(wire), testHost);
  await store.start();
  await store.selectThread("t");
  const first = store.retainThread("other");
  const second = store.retainThread("other");
  await tick();
  expect(reads).toEqual(["t", "other"]);
  expect(wire.asked.filter((c) => c === "mark_read")).toHaveLength(1);
  first();
  first();
  expect(store.inView("other")).toBe(true);
  wire.emit(++seq, { type: "thread", thread: threads[1] });
  expect(wire.asked.filter((c) => c === "mark_read")).toHaveLength(2);
  wire.emit(++seq, { type: "turnEnded", thread: "other", turn: "a", state: { state: "completed" } });
  await tick();
  expect(reads.at(-1)).toBe("other");
  expect(reads).toHaveLength(3);
  seq += 2;
  wire.mark(seq);
  await tick();
  expect(store.get().thread).toBe("t");
  expect(store.get().model!.views.t.seq).toBe(seq);
  expect(store.get().model!.views.other.seq).toBe(seq);
  second();
  seq++;
  wire.mark(seq);
  await tick();
  expect(Object.keys(store.get().model!.views)).toEqual(["t"]);
  expect(reads.filter((id) => id === "other")).toHaveLength(3);
  store.dispose();
});

it("waits for a snapshot before reading a thread retained by a headless host", async () => {
  const wire = new Wire(async (command) => {
    if (command === "snapshot") return snapshot(0);
    if (command === "read_thread") return { summary, turns: [], seq: 0 };
    return [];
  });
  const store = new Store(createEngineClient(wire), testHost);
  const release = store.retainThread(summary.id);
  expect(wire.asked).toEqual([]);
  await store.start();
  expect(wire.asked.filter((c) => c === "read_thread")).toHaveLength(1);
  expect(store.get().model!.views[summary.id].summary).toEqual(summary);
  release();
  release();
  expect(store.inView(summary.id)).toBe(false);
  store.dispose();
});
