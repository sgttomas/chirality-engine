import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import { ConversationScope } from "../state";
import { Conversation } from "./Conversation";
import { nameOf } from "../state/selectors";
import { mount, settle } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

const recording = () => new ReplayTransport(engineData("assignment_cross_harness"));

it("opens the assigned thread and its lead from one another and sends to each on its own harness", async () => {
  const replay = recording();
  const { store } = await mount(replay.client);
  await act(async () => void replay.play());
  const worker = replay.data.after.threads.find((t) => t.assignedBy)!;
  const lead = replay.data.after.threads.find((t) => t.id === worker.assignedBy)!;
  expect([lead.harness, worker.harness]).toEqual(["codex", "claudeCode"]);
  await act(() => store.selectThread(lead.id));
  const conversation = within(screen.getByRole("main"));
  expect(conversation.getAllByRole("button", { name: nameOf(worker) })).toHaveLength(2);
  for (const thread of [worker, lead]) {
    const link = thread === worker
      ? conversation.getByRole("button", { name: `Assigned ${nameOf(worker)}` })
      : within(screen.getByRole("heading").closest("header")!).getByRole("button", { name: nameOf(lead) });
    await userEvent.click(link);
    await settle();
    expect(store.get().thread).toBe(thread.id);
    expect(store.get().model!.views[thread.id].turns).toEqual(replay.data.reads.find((r) => r.view.summary.id === thread.id)!.view.turns);
    const text = `Follow up on ${thread.harness}`;
    await userEvent.type(conversation.getByRole("textbox"), text);
    await userEvent.click(conversation.getByRole("button", { name: "Send" }));
    expect(replay.sent.at(-1)).toMatchObject({ command: "send", args: { thread: thread.id, message: { text } } });
  }
  expect(replay.sent).toHaveLength(2);
});

it.each(["codex", "claudeCode"])("targets Stop at the selected %s thread during the assignment", async (harness) => {
  const replay = recording();
  const interrupt = vi.spyOn(replay.client, "interrupt");
  const { store } = await mount(replay.client);
  const worker = replay.data.after.threads.find((t) => t.assignedBy)!;
  const target = replay.data.after.threads.find((t) => t.harness === harness)!;
  await act(async () => void replay.play((e) => e.type === "turnStarted" && e.thread === worker.id));
  await act(() => store.selectThread(target.id));
  expect(store.get().model!.snapshot.threads.map((t) => t.status.state)).toEqual(["working", "working"]);
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(interrupt.mock.calls).toEqual([[target.id]]);
});

it("keeps Steer and Queue on their own threads in two live host panes", async () => {
  const replay = recording();
  const { threads } = replay.data.after;
  const worker = threads.find((t) => t.assignedBy)!;
  const lead = threads.find((t) => t.id === worker.assignedBy)!;
  const { store } = await mount(replay.client, <>
    {[lead, worker].map((t) => (
      <section key={t.id} aria-label={t.id}>
        <ConversationScope project={t.project} thread={t.id}><Conversation /></ConversationScope>
      </section>
    ))}
  </>);
  await act(async () => void replay.play((e) => e.type === "turnStarted" && e.thread === worker.id));
  await settle();
  const pane = (id: string) => within(screen.getByRole("region", { name: id }));
  await userEvent.type(pane(lead.id).getByRole("textbox"), "Steer the lead");
  await userEvent.type(pane(worker.id).getByRole("textbox"), "Queue for the worker");
  expect(pane(lead.id).queryByRole("button", { name: "Queue" })).toBeNull();
  expect(pane(worker.id).queryByRole("button", { name: "Steer" })).toBeNull();
  await userEvent.click(pane(worker.id).getByRole("button", { name: "Queue" }));
  expect(pane(lead.id).getByRole("textbox")).toHaveValue("Steer the lead");
  await userEvent.click(pane(lead.id).getByRole("button", { name: "Steer" }));
  expect(replay.sent).toMatchObject([
    { command: "send", args: { thread: worker.id, message: { text: "Queue for the worker" } } },
    { command: "send", args: { thread: lead.id, message: { text: "Steer the lead" } } },
  ]);
  expect(store.get().thread).toBeNull();
});
