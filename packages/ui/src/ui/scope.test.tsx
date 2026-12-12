import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import { ConversationScope, useProjectRoot, useStore } from "../state";
import { draftKey } from "../state/drafts";
import { fakeEngine, mount, notices, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";
import { noticeFor, useNotifications } from "./notify";
import { Conversation } from "./Conversation";
import { EngineRegion } from "./EngineRegion";
import { Composer } from "./composer/Composer";
import { nameOf } from "../state/selectors";

beforeEach(() => localStorage.clear());

const signedIn = (name: string) => new ReplayTransport(engineData(name), (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));

function Location() {
  const state = useStore((s) => s);
  return <output>{useProjectRoot()} {state.thread}</output>;
}

it("keeps drafts, navigation, sends and themes local to the host's two mounted conversations", async () => {
  const replay = signedIn("assignment");
  const { projects, threads } = replay.data.after;
  const worker = threads.find((t) => t.assignedBy)!;
  const lead = threads.find((t) => t.id === worker.assignedBy)!;
  const open = vi.fn();
  const { store } = await mount(replay.client, <>
    <button className="primary">Host</button>
    {[lead, worker].map((t) => (
      <section key={t.id} aria-label={t.id}>
        <ConversationScope project={t.project} thread={t.id} onOpenThread={open}>
          <Location />
          <Conversation />
        </ConversationScope>
      </section>
    ))}
    <ConversationScope project="unrelated" thread={lead.id}><span>Wrong project</span></ConversationScope>
  </>);
  const host = screen.getByRole("button", { name: "Host" });
  host.focus();
  await act(async () => void replay.play((e) => e.type === "turnStarted" && e.thread === worker.id));
  await settle();
  expect(screen.getAllByRole("button", { name: "Stop" })).toHaveLength(2);
  expect(store.get().thread).toBeNull();
  await act(async () => void replay.play());
  await settle();
  expect(host).toHaveFocus();
  expect(host.closest(".chirality")).toBeNull();
  expect(screen.queryByText("Wrong project")).toBeNull();
  const pane = (id: string) => within(screen.getByRole("region", { name: id }));
  for (const thread of [lead, worker]) {
    const view = pane(thread.id);
    expect(view.getByRole("status")).toHaveTextContent(projects.find((p) => p.id === thread.project)!.path);
    expect(view.getByRole("status")).toHaveTextContent(thread.id);
    expect(view.getByRole("main").closest(".chirality")).toBeTruthy();
    expect(view.getByRole("heading", { name: nameOf(thread) })).toBeVisible();
    fireEvent.change(view.getByRole("textbox"), { target: { value: nameOf(thread) } });
  }
  await userEvent.click(pane(lead.id).getByRole("button", { name: `Assigned ${nameOf(worker)}` }));
  const heading = pane(worker.id).getByRole("heading").closest("header")!;
  await userEvent.click(within(heading).getByRole("button", { name: nameOf(lead) }));
  expect(open.mock.calls).toEqual([[worker.id], [lead.id]]);
  expect(store.get().thread).toBeNull();
  await userEvent.click(pane(worker.id).getByRole("button", { name: "Send" }));
  expect(replay.sent).toMatchObject([{ args: { thread: worker.id, message: { text: nameOf(worker) } } }]);
  expect(pane(lead.id).getByRole("textbox")).toHaveValue(nameOf(lead));
  expect(pane(worker.id).getByRole("textbox")).toHaveValue("");
});

it("opens a new thread through the host without changing the default selection", async () => {
  const replay = signedIn("text_turn");
  const project = replay.data.after.projects[0].id;
  const open = vi.fn();
  const { store } = await mount(replay.client,
    <ConversationScope project={project} thread={null} onOpenThread={open}>
      <EngineRegion><Composer /></EngineRegion>
    </ConversationScope>,
  );
  if (!store.get().project) await act(async () => void replay.play((e) => e.type === "projects"));
  await userEvent.type(screen.getByRole("textbox"), "Hello");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  expect(open.mock.calls).toEqual([[replay.data.after.threads[0].id]]);
  expect(store.get().thread).toBeNull();
});

it("leaves page shortcuts to the host while a scoped approval is waiting", async () => {
  const replay = signedIn("file_change");
  const thread = replay.data.after.threads[0];
  await mount(replay.client,
    <ConversationScope project={thread.project} thread={thread.id}><Conversation /></ConversationScope>,
  );
  await act(async () => void replay.play((e) => e.type === "pending"));
  expect(screen.getByRole("dialog")).toBeVisible();
  fireEvent.keyDown(document, { key: "Enter" });
  fireEvent.keyDown(document, { key: "Escape" });
  expect(replay.answers).toEqual([]);
  await userEvent.click(screen.getByRole("button", { name: "Allow" }));
  expect(replay.answers).toHaveLength(1);
});

it("does not answer a scoped question on a page-wide number key", async () => {
  const replay = signedIn("question");
  const thread = replay.data.after.threads[0];
  await mount(replay.client,
    <ConversationScope project={thread.project} thread={thread.id}><Conversation /></ConversationScope>,
  );
  await act(async () => void replay.play((e) => e.type === "pending"));
  const option = within(screen.getByRole("dialog")).getAllByRole("button")[0];
  expect(option.querySelector("kbd")).toBeNull();
  fireEvent.keyDown(document, { key: "1" });
  expect(replay.answers).toHaveLength(0);
  expect(option).toBeVisible();
  await userEvent.click(option);
  expect(replay.answers).toHaveLength(1);
});

it("selects a new thread by default when the host sends a project draft through the store", async () => {
  const { store } = await mount(fakeEngine(), <Location />);
  const project = store.get().project!;
  const key = draftKey(null, project);
  await act(async () => {
    store.editDraft(key, { text: "Start here" });
    await store.sendDraft(key, project, null, "codex", { access: "ask", values: {} });
  });
  const [created] = store.get().model!.snapshot.threads;
  expect(store.get().thread).toBe(created.id);
  expect(screen.getByRole("status")).toHaveTextContent(created.id);
  expect(store.draft(key).text).toBe("");
});

function Notifications() {
  useNotifications();
  return null;
}

it.each([true, false])("considers mounted conversations for desktop notices when focused=%s", async (focused) => {
  const replay = signedIn("text_turn");
  const thread = replay.data.after.threads[0];
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(focused);
  notices.length = 0;
  try {
    await mount(replay.client, <>
      <Notifications />
      <ConversationScope project={thread.project} thread={thread.id}><Conversation /></ConversationScope>
    </>);
    await act(async () => void replay.play((e) => e.type === "turnStarted"));
    await settle();
    await act(async () => void replay.play());
    expect(notices).toHaveLength(focused ? 0 : 1);
  } finally {
    focus.mockRestore();
  }
});

it("keeps a child's approval quiet when its parent is the default selection", async () => {
  const replay = signedIn("subagent");
  const { store } = await mount(replay.client, <Location />);
  await act(async () => void replay.play((e) => e.type === "pending"));
  const request = replay.data.events.find((e) => e.type === "thread" && e.thread.status.state === "needsApproval");
  if (request?.type !== "thread" || !request.thread.subagent) throw new Error("Missing child approval");
  expect(noticeFor(request, store.get(), true)).toBeTruthy();
  await act(() => store.selectThread(request.thread.subagent!.parent));
  expect(noticeFor(request, store.get(), true)).toBeNull();
  expect(noticeFor(request, store.get(), false)).toBeTruthy();
});
