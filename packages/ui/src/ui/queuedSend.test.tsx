import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it } from "vitest";

import { mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

async function running(name: string) {
  const replay = new ReplayTransport(engineData(name), (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const { store } = await mount(replay.client);
  const started = await act(async () => replay.play((e) => e.type === "turnStarted"));
  if (started?.type !== "turnStarted") throw new Error("No starting turn");
  await act(() => store.selectThread(started.thread));
  await settle();
  return { replay, store, thread: started.thread };
}

const draft = (text: string) => fireEvent.change(screen.getByRole("textbox"), { target: { value: text } });
const waiting = () => screen.queryByRole("list", { name: "Queued messages" });

it.each(["claudeCode", "antigravity"])("queues %s sends in engine order while Stop stays available", async (harness) => {
  const { replay, thread } = await running(`${harness}_queued_send`);
  const entries = replay.data.events.filter((e) => e.type === "queued").map((e) => e.queued);
  expect(entries).toHaveLength(2);
  for (const [i, entry] of entries.entries()) {
    draft(entry.message.text);
    expect(screen.queryByRole("button", { name: "Steer" })).toBeNull();
    expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
    if (i === 0) await userEvent.click(screen.getByRole("button", { name: "Queue" }));
    else {
      screen.getByRole("textbox").focus();
      await userEvent.keyboard("{Enter}");
    }
    expect(replay.sent).toHaveLength(i + 1);
    expect(replay.sent[i]).toMatchObject({ command: "send", args: { thread, message: entry.message, settings: { access: "unknown", values: {} } } });
    expect(screen.getByRole("textbox")).toHaveValue("");
    expect(screen.queryByText(entry.message.text)).toBeNull();
    await act(async () => void replay.play((e) => e.type === "queued"));
    expect(within(waiting()!).getAllByRole("listitem").map((li) => li.textContent)).toEqual(entries.slice(0, i + 1).map((q) => q.message.text));
  }
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(replay.calls).toContain("interrupt");
  await act(async () => void replay.play((e) => e.type === "turnEnded"));
  expect(within(waiting()!).getAllByRole("listitem")).toHaveLength(2);
  for (const { message } of entries) {
    await act(async () => void replay.play((e) => e.type === "dequeued"));
    expect(screen.queryByText(message.text)).toBeNull();
    await act(async () => void replay.play((e) => e.type === "item" && e.item.body.kind === "userMessage"));
    expect(screen.getByText(message.text)).toBeVisible();
  }
  expect(waiting()).toBeNull();
  await act(async () => void replay.play());
  expect(screen.getAllByText(/STUB\[(first|second)\]/).map((el) => el.textContent)).toEqual(entries.map((q) => q.message.text));
});

it("steers a running turn on Codex and never adds a queue entry", async () => {
  const { replay, thread } = await running("text_turn");
  draft("One more point");
  expect(screen.queryByRole("button", { name: "Queue" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Steer" }));
  expect(replay.sent).toMatchObject([{ command: "send", args: { thread, message: { text: "One more point" } } }]);
  expect(waiting()).toBeNull();
});

it("keeps the draft when a running session refuses the send and adds no local queue entry", async () => {
  const { replay } = await running("claudeCode_queued_send");
  replay.refuse.set("send", { kind: "invalid", message: "The session ended." });
  draft("Still needed");
  await userEvent.click(screen.getByRole("button", { name: "Queue" }));
  expect(screen.getByRole("textbox")).toHaveValue("Still needed");
  expect(waiting()).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent("The session ended.");
});

it.each(["text_turn", "claudeCode_queued_send", "antigravity_queued_send"])("switches actions only with the declared flags in %s", async (name) => {
  const { replay, thread, store } = await running(name);
  const snapshot = store.get().model!.snapshot;
  const harness = snapshot.threads.find((t) => t.id === thread)!.harness;
  const state = snapshot.harnesses.find((h) => h.harness === harness)!;
  const capabilities = state.capabilities;
  const actions = capabilities.actions.filter((action) => action !== "steer");
  const button = (name: string) => screen.queryByRole("button", { name });
  draft("One more point");
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...capabilities, actions } } }));
  expect(button("Queue")).toBeEnabled();
  expect(button("Steer")).toBeNull();
  expect(button("Stop")).toBeEnabled();
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...capabilities, actions: [...actions, "steer"] } } }));
  expect(button("Steer")).toBeEnabled();
  expect(button("Queue")).toBeNull();
  expect(button("Stop")).toBeNull();
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...capabilities, actions: [] } } }));
  expect(button("Queue")).toBeNull();
  expect(button("Steer")).toBeNull();
  expect(button("Stop")).toBeNull();
  fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
  expect(replay.sent).toHaveLength(0);
  expect(screen.getByRole("textbox")).toHaveValue("One more point");
});

it("does not show waiting messages on another thread", async () => {
  const { replay, store, thread } = await running("antigravity_queued_send");
  await act(async () => void replay.play((e) => e.type === "queued"));
  expect(waiting()).toBeVisible();
  act(() => store.selectProject(store.get().project!));
  expect(waiting()).toBeNull();
  await act(() => store.selectThread(thread));
  expect(waiting()).toBeVisible();
});

it.each(["text_turn", "claudeCode_queued_send", "antigravity_queued_send"])("shows fork only when the engine declares it in %s", async (name) => {
  const { replay, thread, store } = await running(name);
  await act(async () => void replay.play());
  await settle();
  const snapshot = store.get().model!.snapshot;
  const harness = snapshot.threads.find((t) => t.id === thread)!.harness;
  const state = snapshot.harnesses.find((h) => h.harness === harness)!;
  const capabilities = state.capabilities;
  const actions = capabilities.actions.filter((action) => action !== "fork");
  const offered = () => screen.queryAllByRole("button", { name: "Fork" }).length > 0;
  expect(offered()).toBe(capabilities.actions.includes("fork"));
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...capabilities, actions } } }));
  expect(offered()).toBe(false);
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...capabilities, actions: [...actions, "fork"] } } }));
  expect(offered()).toBe(true);
});

it.each(["claudeCode", "antigravity"])("keeps %s in Queue between turns until the last delivery", async (harness) => {
  const { replay, thread } = await running(`${harness}_queued_send`);
  const reads = replay.optionReads.length;
  const button = (name: string) => screen.queryByRole("button", { name });
  const noChanges = () => {
    expect(replay.optionReads).toHaveLength(reads);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(button("Send")).toBeNull();
    expect(button("Steer")).toBeNull();
    expect(button("Fork")).toBeNull();
    expect(button("Revert")).toBeNull();
  };

  for (const count of [2, 1]) {
    await act(async () => void replay.play((e) => e.type === "turnEnded"));
    await settle();
    expect(within(waiting()!).getAllByRole("listitem")).toHaveLength(count);
    expect(button("Stop")).toBeNull();
    draft("Another message");
    noChanges();
    expect(button("Queue")).toBeEnabled();
    if (count === 2) {
      await userEvent.click(button("Queue")!);
      expect(replay.sent).toMatchObject([{ command: "send", args: { thread, settings: { access: "unknown", values: {} } } }]);
      expect(within(waiting()!).getAllByRole("listitem")).toHaveLength(2);
    }

    await act(async () => void replay.play((e) => e.type === "dequeued"));
    noChanges();
    await act(async () => void replay.play((e) => e.type === "turnStarted"));
    expect(button("Stop")).toBeEnabled();
    noChanges();
  }
  expect(waiting()).toBeNull();
  // The queue recording has no menu read. Supply the harness's recorded idle options.
  replay.data.options = engineData(harness).options;
  await act(async () => void replay.play());
  await settle();
  expect(replay.optionReads).toHaveLength(reads + 1);
  expect(button("Send")).toBeEnabled();
  expect(button("Queue")).toBeNull();
});
