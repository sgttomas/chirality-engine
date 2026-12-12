import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import { mount, settle } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

async function open(name: string) {
  const engine = new ReplayTransport(engineData(name));
  const { store } = await mount(engine.client);
  const start = await act(async () => engine.play((e) => e.type === "thread"));
  if (start?.type !== "thread") throw new Error("Missing parent thread");
  await act(() => store.selectThread(start.thread.id));
  return { engine, store, thread: start.thread.id };
}

async function claude(kind: string) {
  const parent = await open(`claudeCode_subagent_${kind}`);
  const event = await act(async () => parent.engine.play((e) => e.type === "item" && e.item.body.kind === "nativeSubagent"));
  if (event?.type !== "item" || event.item.body.kind !== "nativeSubagent") throw new Error("Missing subagent");
  const agent = event.item.body;
  const view = within(screen.getByRole("region", { name: agent.task }));
  expect(view.getByRole("button", { name: "Stop subagent" })).toBeEnabled();
  expect(parent.store.get().model!.snapshot.threads).toHaveLength(1);
  return { ...parent, agent, view };
}

it.each(["foreground", "background"])("follows a %s Claude Code subagent inside its parent's turn", async (kind) => {
  const { engine, view, thread, store } = await claude(kind);
  await act(async () => void engine.play((e) => e.type === "item" && e.item.body.kind === "nativeSubagent" && e.item.body.items.length > 0));
  await settle();
  expect(view.getByRole("button", { name: "Stop subagent" })).toBeEnabled();
  expect(view.getByText("Bash", { selector: "code" })).toBeInTheDocument();
  await act(async () => void engine.play());
  await settle();
  expect(store.get().thread).toBe(thread);
  expect(view.getAllByText("Subagent made the file.")).toHaveLength(1);
  expect(view.queryByRole("button", { name: "Stop subagent" })).toBeNull();
});

it("stops just the named Claude Code subagent and follows the supplier's result", async () => {
  const { engine, agent, thread, view } = await claude("stop");
  const stop = vi.spyOn(engine.client, "stopSubagent");
  await userEvent.click(view.getByRole("button", { name: "Stop subagent" }));
  expect(stop.mock.calls).toEqual([[thread, agent.id]]);
  expect(engine.calls).not.toContain("interrupt");
  await act(async () => void engine.play());
  expect(view.getByText("Stopped")).toBeVisible();
  expect(view.queryByRole("button")).toBeNull();
});

it("shows Antigravity's invocation once as a tool call without a subagent action", async () => {
  const { engine, store } = await open("antigravity_subagent");
  await act(async () => void engine.play());
  await settle();
  expect(screen.getAllByText(/invoke_subagent/, { selector: "code" })).toHaveLength(1);
  expect(store.get().model!.snapshot.threads).toHaveLength(1);
  expect(screen.queryByRole("button", { name: "Stop subagent" })).toBeNull();
});

it("withdraws only the native child's Stop when the harness drops stopSubagent", async () => {
  const { engine, store, agent, view } = await claude("stop");
  const state = store.get().model!.snapshot.harnesses.find((h) => h.harness === "claudeCode")!;
  const actions = state.capabilities.actions.filter((action) => action !== "stopSubagent");
  act(() => engine.emit({ type: "harness", state: { ...state, capabilities: { ...state.capabilities, actions } } }));
  expect(screen.getByRole("region", { name: agent.task })).toBeVisible();
  expect(view.queryByRole("button", { name: "Stop subagent" })).toBeNull();
  expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  act(() => engine.emit({ type: "harness", state }));
  expect(view.getByRole("button", { name: "Stop subagent" })).toBeEnabled();
});
