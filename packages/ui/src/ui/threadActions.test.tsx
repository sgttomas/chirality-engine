import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import { mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

const recording = (name: string) => new ReplayTransport(engineData(name), (s) =>
  codexAccount(s, { state: "signedIn", email: null, plan: null }));

it.each(["fork", "claudeCode_fork"])("opens the recorded fork through the selected message in %s", async (name) => {
  const replay = recording(name);
  const { store } = await mount(replay.client);
  const forks = vi.spyOn(replay.client, "fork");
  const at = replay.data.events.findIndex((e) => e.type === "thread" && e.thread.forkedFrom);
  const child = replay.data.reads.find((r) => r.afterEvents === at + 1)!.view;
  const parent = child.summary.forkedFrom!;
  await act(async () => void replay.play((e) => e === replay.data.events[at - 1]));
  await act(() => store.selectThread(parent));
  await settle();
  const turns = store.get().model!.views[parent].turns;
  expect(turns).toHaveLength(2);
  await expect(replay.client.fork(parent, turns[1].id)).rejects.toMatchObject({ kind: "invalid" });
  forks.mockClear();
  await userEvent.click(screen.getAllByRole("button", { name: "Fork" })[0]);
  await settle();
  expect(forks.mock.calls).toEqual([[parent, turns[0].id]]);
  expect(store.get().thread).toBe(child.summary.id);
  expect(store.get().model!.views[child.summary.id].turns).toEqual(child.turns);
  expect(child.turns).toHaveLength(1);
});

it("targets Stop at a running Codex child through its own thread", async () => {
  const replay = recording("subagent");
  const { store } = await mount(replay.client);
  const interrupt = vi.spyOn(replay.client, "interrupt");
  const child = await act(async () => replay.play((e) => e.type === "thread" && !!e.thread.subagent && e.thread.status.state === "working"));
  if (child?.type !== "thread") throw new Error("Missing subagent");
  await act(async () => void replay.play((e) => e.type === "turnStarted" && e.thread === child.thread.id));
  await act(() => store.selectThread(child.thread.id));
  const state = store.get().model!.snapshot.harnesses.find((h) => h.harness === "codex")!;
  const actions = state.capabilities.actions.filter((action) => action !== "stop");
  expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  act(() => replay.emit({ type: "harness", state: { ...state, capabilities: { ...state.capabilities, actions } } }));
  expect(store.get().thread).toBe(child.thread.id);
  expect(store.get().model!.views[child.thread.id].turns.at(-1)?.state.state).toBe("running");
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  act(() => replay.emit({ type: "harness", state }));
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(interrupt.mock.calls).toEqual([[child.thread.id]]);
  expect(replay.calls).not.toContain("stop_subagent");
});

it("shows every recorded file change inline and opens the full diff in the side panel", async () => {
  const replay = recording("file_change");
  const { store } = await mount(replay.client);
  await act(async () => void replay.play());
  const view = replay.data.reads.at(-1)!.view;
  await act(() => store.selectThread(view.summary.id));
  const files = view.turns.flatMap((turn) => turn.items.flatMap(({ body }) => body.kind === "fileChange" ? body.files : []));
  expect(files.length).toBeGreaterThan(0);
  for (const file of files) {
    const name = file.path.split("/").at(-1)!;
    const main = within(screen.getByRole("main"));
    const added = file.diff.trim();
    expect(within(main.getByRole("table")).getByText(added)).toBeVisible();
    await userEvent.click(main.getByRole("button", { name: (label) => label.includes(name) }));
    expect(within(screen.getByRole("complementary")).getByText(added)).toBeVisible();
  }
});
