import { act, fireEvent, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { ConversationScope } from "../state";
import { Conversation } from "./Conversation";
import { mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

it.each([
  ["claudeCode", "needsApproval"],
  ["antigravity", "needsApproval"],
  ["claudeCode_subagent_foreground", "needsApproval"],
  ["claudeCode", "needsAnswer"],
  ["antigravity", "needsAnswer"],
  ["command_approved", "needsApproval"],
  ["question", "needsAnswer"],
])("keeps the running controls while opening %s at %s", async (name, status) => {
  const replay = new ReplayTransport(engineData(name), (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const { store } = await mount(replay.client);
  const waiting = await act(async () => replay.play((e) => e.type === "thread" && e.thread.status.state === status));
  if (waiting?.type !== "thread") throw new Error("Missing waiting thread");
  const { id, harness } = waiting.thread;
  const state = store.get().model!.snapshot.harnesses.find((h) => h.harness === harness)!;
  const steer = state.capabilities.actions.includes("steer");
  const options = replay.optionReads.length;
  let release!: () => void;
  const blocked = new Promise<void>((resolve) => { release = resolve; });
  const read = replay.client.readThread.bind(replay.client);
  vi.spyOn(replay.client, "readThread").mockImplementation(async (thread) => {
    await blocked;
    return read(thread);
  });
  let selecting!: Promise<void>;
  await act(async () => { selecting = store.selectThread(id); });
  await settle();
  expect(store.get().model!.views[id]).toBeUndefined();
  expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  fireEvent.change(screen.getAllByRole("textbox").find((el) => el.matches("textarea.composer-input"))!, { target: { value: "Follow up" } });
  const check = () => {
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    expect(screen.getByRole("button", { name: steer ? "Steer" : "Queue" })).toBeEnabled();
    if (!steer) expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
    expect(replay.optionReads).toHaveLength(options);
    expect(replay.answers).toHaveLength(0);
  };
  check();
  await act(async () => {
    release();
    await selecting;
  });
  expect(store.get().model!.views[id].turns.at(-1)?.state.state).toBe("running");
  check();
});

it.each(["claudeCode", "antigravity"])("keeps Stop and Queue when the first read fails during a %s approval", async (name) => {
  const replay = new ReplayTransport(engineData(name));
  const { store } = await mount(replay.client);
  const waiting = await act(async () => replay.play((e) => e.type === "thread" && e.thread.status.state === "needsApproval"));
  if (waiting?.type !== "thread") throw new Error("Missing approval");
  const options = replay.optionReads.length;
  replay.refuse.set("read_thread", { kind: "invalid", message: "History unavailable." });
  await act(() => store.selectThread(waiting.thread.id));
  await settle();
  expect(store.get().model!.views[waiting.thread.id]).toBeUndefined();
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "Follow up" } });
  expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "Queue" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
  expect(replay.optionReads).toHaveLength(options);
  expect(replay.answers).toHaveLength(0);
});

it("does not treat an approval between turns as a running parent after the read", async () => {
  const replay = new ReplayTransport(engineData("claudeCode_subagent_background"));
  const { store } = await mount(replay.client);
  const waiting = await act(async () => replay.play((e) => e.type === "thread" && e.thread.status.state === "needsApproval"));
  if (waiting?.type !== "thread") throw new Error("Missing background approval");
  await act(() => store.selectThread(waiting.thread.id));
  await settle();
  expect(store.get().model!.views[waiting.thread.id].turns.at(-1)?.state.state).toBe("completed");
  expect(screen.getByRole("dialog")).toBeVisible();
  expect(screen.getByRole("button", { name: "Stop subagent" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Queue" })).toBeNull();
  expect(replay.answers).toHaveLength(0);
});

it.each(["claudeCode", "antigravity"])("keeps the live %s approval usable in a scoped pane after an install failure", async (name) => {
  const engine = new ReplayTransport(engineData(name));
  const waiting = engine.data.events.find((e) => e.type === "thread" && e.thread.status.state === "needsApproval");
  if (waiting?.type !== "thread") throw new Error("Missing approval");
  const { id, project, harness } = waiting.thread;
  const state = engine.data.before.harnesses.find((h) => h.harness === harness)!;
  expect(state.runtime.state).toBe("running");
  engine.refuse.set("read_thread", { kind: "invalid", message: "History unavailable." });
  const { store } = await mount(engine.client,
    <ConversationScope project={project} thread={id}><Conversation /></ConversationScope>,
  );
  await act(async () => void engine.play((e) => e === waiting));
  act(() => engine.emit({ type: "harness", state: { ...state, install: { state: "failed", message: "Install unavailable." } } }));
  await settle();
  expect(store.get().thread).toBeNull();
  expect(store.get().model!.views[id]).toBeUndefined();
  expect(screen.getByRole("dialog")).toBeVisible();
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "Follow up" } });
  expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "Queue" })).toBeEnabled();
  expect(engine.optionReads).toHaveLength(0);
});
