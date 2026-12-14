import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import reopenedPatches from "../../../../crates/engine/src/testkit/export/patches.json";
import { changesOf, StandardLayout, standardTabs, type Item, type PanelView } from "../index";
import { bridge } from "../fake/fixtures";
import { fakeEngine, mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

// Public items read after restarting Engine over a scripted Codex.
const items = reopenedPatches as Item[];

beforeEach(() => localStorage.clear());

async function reopened(patches: Item[]) {
  const recorded = engineData("file_change");
  const view = recorded.reads.at(-1)!.view;
  view.turns[0].items = structuredClone(patches);
  const replay = new ReplayTransport(recorded, (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const { store } = await mount(replay.client, <StandardLayout panel="changes" />);
  await act(async () => void replay.play());
  await act(() => store.selectThread(view.summary.id));
  await settle();
  return { replay, view, conversation: screen.getByRole("main"), panel: screen.getByRole("complementary") };
}

it.each(items)("keeps the patch for $id but only lists a reported completion as a change", async (item) => {
  const { view, conversation, panel, replay } = await reopened([item]);
  expect(item.done).toBe(true);
  const completed = item.id === "allowed";
  expect.soft(changesOf(view)).toHaveLength(completed ? 1 : 0);
  expect.soft(panel.querySelectorAll(".panel-diff")).toHaveLength(completed ? 1 : 0);
  expect.soft(conversation.querySelectorAll("button.change-head")).toHaveLength(completed ? 1 : 0);
  expect(within(conversation).getByRole("table")).toHaveTextContent("estimate");
  if (!completed) {
    const outcome = item.body.kind === "fileChange" ? item.body.status : undefined;
    const label = conversation.querySelector(".change-outcome");
    expect(label).toBeVisible();
    expect(label).toHaveAttribute("data-status", outcome ?? "unknown");
    await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
    await settle();
    expect(replay.reads).toHaveLength(0);
  }
});

it("counts the completed patch once when the same file also has declined, failed and unknown outcomes", async () => {
  const { view, conversation, panel } = await reopened(items);
  expect(within(conversation).getAllByRole("table")).toHaveLength(items.length);
  expect(changesOf(view)).toHaveLength(1);
  expect(panel.querySelectorAll(".panel-diff")).toHaveLength(1);
});

it("keeps a started patch out of the completed list", async () => {
  const started = engineData("file_change").events.find((e) => e.type === "item" && e.item.body.kind === "fileChange" && !e.item.done);
  if (started?.type !== "item") throw new Error("missing the recorded proposal");
  const { view, conversation } = await reopened([started.item]);
  expect(changesOf(view)).toHaveLength(0);
  expect(conversation.querySelector(".change-outcome")).toHaveAttribute("data-status", "running");
});

it("a declined edit in the fake host leaves the original contents intact", async () => {
  const engine = fakeEngine({ autoAnswer: () => ({ kind: "decline" }) });
  const path = "scope/SOW-01-foundations.md";
  const before = await engine.readFile(bridge.id, path);
  const message = { text: "Write the scope.", attachments: [], threads: [], workflow: null };
  const id = await engine.startThread(bridge.id, "codex", message, { access: "ask", values: {} });
  await engine.settled(id);
  const view = await engine.readThread(id);
  const patch = view.turns[0].items.find((i) => i.body.kind === "fileChange");
  expect(patch?.body).toMatchObject({ status: "declined" });
  expect(changesOf(view)).toHaveLength(0);
  expect(await engine.readFile(bridge.id, path)).toBe(before);
});

it.each([
  ["Update the quantities.", "decline", "estimate/quantities.csv"],
  ["Update the quantities.", "allow", "estimate/quantities.csv"],
  ["Try 22 m instead.", "allow", "estimate/basis.md"],
] as const)("keeps completed edits for %s with %s on the requested operation", async (text, kind, path) => {
  const engine = fakeEngine({ autoAnswer: (r) => r.kind === "question" ? { kind: "answers", answers: [["class", "Class 4"]] } : { kind } });
  const before = await engine.readFile(bridge.id, path);
  const id = await engine.startThread(bridge.id, "codex", { text, attachments: [], threads: [], workflow: null }, { access: "ask", values: {} });
  await engine.settled(id);
  const view = await engine.readThread(id);
  expect(changesOf(view).map((change) => change.path)).toEqual([`${bridge.path}/${path}`]);
  expect(await engine.readFile(bridge.id, path)).not.toBe(before);
  expect(view.turns[0].items.some((i) => i.body.kind === "command")).toBe(path.endsWith(".csv") && kind === "allow");
});

it("leaves the completed patch's preview behind when opening a thread that declined the same file", async () => {
  let allow = true;
  const engine = fakeEngine({ autoAnswer: () => allow ? { kind: "allow" } : { kind: "decline" } });
  async function scope() {
    const message = { text: "Write the scope.", attachments: [], threads: [], workflow: null };
    const id = await engine.startThread(bridge.id, "codex", message, { access: "ask", values: {} });
    await engine.settled(id);
    return id;
  }
  const accepted = await scope();
  allow = false;
  const declined = await scope();
  let selected: string | null | undefined;
  const tabs = standardTabs.map((tab) => ({
    ...tab,
    render: (view: PanelView) => {
      selected = view.file;
      return tab.render(view);
    },
  }));
  const { store } = await mount(engine, <StandardLayout panel="changes" panelTabs={tabs} />);
  await act(() => store.selectThread(accepted));
  await settle();
  const panel = screen.getByRole("complementary");
  await userEvent.click(within(screen.getByRole("main")).getByRole("button", { name: /SOW-01-foundations.md/ }));
  await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
  await settle();
  expect(panel.querySelector(".panel-preview")).toHaveTextContent("SOW-01");
  expect(selected).toContain("SOW-01");
  await act(() => store.selectThread(declined));
  await settle();
  expect(panel.querySelector(".panel-preview")).toBeNull();
  expect(selected).toBeNull();
});

it("reads a file again when a later edit completes while Preview stays open", async () => {
  const engine = fakeEngine({ autoAnswer: () => ({ kind: "allow" }) });
  const message = (text: string) => ({ text, attachments: [], threads: [], workflow: null });
  const settings = { access: "ask" as const, values: {} };
  const id = await engine.startThread(bridge.id, "codex", message("Write the scope."), settings);
  await engine.settled(id);
  const { store } = await mount(engine, <StandardLayout panel="changes" />);
  await act(() => store.selectThread(id));
  await settle();
  const reads = vi.spyOn(engine, "readFile");
  const panel = screen.getByRole("complementary");
  await userEvent.click(within(screen.getByRole("main")).getByRole("button", { name: /basis.md/ }));
  await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
  await settle();
  expect(panel.querySelector(".panel-preview")).not.toHaveTextContent("22 m");
  await act(async () => {
    await engine.send(id, message("Try 22 m instead."), settings);
    await engine.settled(id);
  });
  await settle();
  expect.soft(reads).toHaveBeenCalledTimes(2);
  expect(await engine.readFile(bridge.id, "estimate/basis.md")).toContain("22 m");
  expect(panel.querySelector(".panel-preview")).toHaveTextContent("22 m");
});
