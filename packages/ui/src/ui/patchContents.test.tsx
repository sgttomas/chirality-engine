import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it } from "vitest";

import { Diff, DiffStat, PanelContext, RightPanel, StandardLayout } from "../index";
import { mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

const lines = (root: Element) => Array.from(root.querySelectorAll(".diff-text"), (el) => el.textContent);

beforeEach(() => localStorage.clear());

async function open() {
  const data = engineData("patch_operations");
  const engine = new ReplayTransport(data, (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const { store } = await mount(engine.client, <StandardLayout panel="changes" />);
  const first = await act(async () => engine.play((e) => e.type === "thread"));
  if (first?.type !== "thread") throw new Error("missing thread");
  await act(() => store.selectThread(first.thread.id));
  await act(async () => void engine.play((e) => e.type === "pending"));
  await settle();
  return { engine, dialog: screen.getByRole("dialog") };
}

function checkFiles(files: NodeListOf<HTMLElement>) {
  const [edited, moved, , added, deleted] = files;
  expect.soft(lines(added)).toEqual(["@@ -1 +1 @@", "--- old", "+++ new"]);
  expect.soft(added.querySelectorAll(".diff-add")).toHaveLength(3);
  expect.soft(lines(edited)).toEqual(["-- old", "++ new"]);
  expect.soft(edited.querySelector(".diff-del .diff-text")).toHaveTextContent("-- old");
  expect.soft(edited.querySelector(".diff-add .diff-text")).toHaveTextContent("++ new");
  expect.soft(lines(deleted)).toEqual(["@@ not a hunk", "-- plain", "++ plain"]);
  expect.soft(deleted.querySelectorAll(".diff-del")).toHaveLength(3);
  const title = moved.querySelector(".ask-file-head, .panel-diff-head, .change-head");
  expect.soft(title).toHaveTextContent("move.txt");
  expect.soft(title).toHaveTextContent("moved.txt");
  const fileRows = moved.querySelectorAll(".diff-add, .diff-del, .diff-context");
  expect.soft(Array.from(fileRows, (row) => row.querySelector(".diff-text")?.textContent)).toEqual(["before", "after"]);
  expect.soft(Array.from(moved.querySelectorAll(".diff-no"), (n) => n.textContent).filter(Boolean)).toEqual(["1", "1"]);
}

it("separates identical text by operation and shows the complete proposal before a decision", async () => {
  const { dialog } = await open();
  const files = dialog.querySelectorAll<HTMLElement>(".ask-file");
  checkFiles(files);
  expect(files[3].querySelector(".diff-stat-add")).toHaveTextContent("+3");
  expect(files[0].querySelector(".diff-stat-add")).toHaveTextContent("+1");
  expect(files[0].querySelector(".diff-stat-del")).toHaveTextContent("1");
  expect(files[4].querySelector(".diff-stat-del")).toHaveTextContent("3");
  expect(lines(files[2])).toHaveLength(12);
  expect(lines(files[2]).at(-1)).toBe("last line");
});

it("keeps the decision keys inactive while reading, then accepts an explicit decision", async () => {
  const { engine, dialog } = await open();
  const reader = within(dialog).getByRole("region");
  reader.focus();
  expect(reader).toHaveFocus();
  await userEvent.keyboard("{Enter}{Escape}");
  expect(engine.answers).toEqual([]);
  await userEvent.click(within(dialog).getByRole("button", { name: "Decline" }));
  expect(engine.answers.map((a) => a.answer.kind)).toEqual(["decline"]);
});

async function secondTurn() {
  const { engine, dialog } = await open();
  await userEvent.click(within(dialog).getByRole("button", { name: "Decline" }));
  await act(async () => void engine.play((e) => e.type === "pending"));
  await settle();
  const panel = screen.getByRole("complementary");
  expect(panel.querySelectorAll(".panel-diff")).toHaveLength(0);
  await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Allow" }));
  await act(async () => void engine.play((e) => e.type === "turnEnded"));
  await settle();
  expect(engine.answers.map((a) => a.answer.kind)).toEqual(["decline", "allow"]);
  return { engine, panel };
}

async function later(engine: ReplayTransport) {
  await act(async () => void engine.play((e) => e.type === "pending"));
  await settle();
  await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Allow" }));
  await act(async () => void engine.play());
  await settle();
}

it("keeps the operations in history, previews a move at its destination and skips a deleted file", async () => {
  const { engine, panel } = await secondTurn();
  const changes = screen.getByRole("main").querySelectorAll(".change");
  expect(changes).toHaveLength(2);
  for (const change of changes) {
    const rows = change.querySelectorAll<HTMLElement>(".change-file");
    checkFiles(rows);
    expect(rows[3].querySelector(".diff-stat-add")).toHaveTextContent("+3");
    expect(rows[4].querySelector(".diff-stat-del")).toHaveTextContent("3");
  }
  expect(changes[0].querySelectorAll('[data-status="declined"]')).toHaveLength(5);
  const files = panel.querySelectorAll<HTMLElement>(".panel-diff");
  expect(files).toHaveLength(5);
  checkFiles(files);
  expect(lines(files[2]).at(-1)).toBe("last line");
  expect(files[4].querySelector("button")).toBeNull();
  await userEvent.click(within(files[1]).getByRole("button"));
  await settle();
  expect(engine.reads).toEqual(["/work/run/project/moved.txt"]);
  expect(panel.querySelector(".panel-preview-pick")).not.toHaveTextContent("remove.txt");
});

it("recognizes file headers only before the hunks and preserves line numbers across hunks", () => {
  const diff = "diff --git a/x b/x\nindex a..b\n--- a/x\n+++ b/x\n@@ -3 +5 @@\n--- old\n+++ new\n@@ -9,2 +12,2 @@ next\n line\n--- /dev/null\n+++ final\n\\ No newline at end of file\n";
  const { container } = render(<Diff diff={diff} />);
  const changed = Array.from(container.querySelectorAll(".diff-add, .diff-del, .diff-context"), (el) => [
    el.querySelector(".diff-text")?.textContent,
    ...Array.from(el.querySelectorAll(".diff-no"), (n) => n.textContent),
  ]);
  expect(changed).toEqual([["-- old", "3", ""], ["++ new", "", "5"], ["line", "9", "12"], ["-- /dev/null", "10", ""], ["++ final", "", "13"]]);
});

it("shows standalone text containing an at-sign line without losing any characters", () => {
  const { container } = render(<Diff diff={"first\n@@ explain\n+++ data\n--- data\n\\literal\nlast\n"} />);
  expect(lines(container)).toEqual(["first", "@@ explain", "+++ data", "--- data", "\\literal", "last"]);
});

it("leaves patch-shaped text literal when the operation is unknown", () => {
  const proposed = engineData("patch_operations").events.find((e) => e.type === "pending");
  if (proposed?.type !== "pending" || proposed.request.request.kind !== "fileChange") throw new Error("missing proposal");
  const diff = proposed.request.request.files[0].diff;
  const { container } = render(<><Diff diff={diff} operation={null} /><DiffStat diff={diff} operation={null} /></>);
  expect(lines(container)).toEqual(["@@ -1 +1 @@", "--- old", "+++ new"]);
  expect(container.querySelectorAll(".diff-add, .diff-del")).toHaveLength(0);
  expect(container.querySelector(".diff-stat")).toBeEmptyDOMElement();
});

it("keeps a header-only fragment intact and counts no lines in an empty addition", () => {
  const { container, rerender } = render(<Diff diff={"--- title\n+++ subtitle\n"} />);
  expect(lines(container)).toEqual(["--- title", "+++ subtitle"]);
  rerender(<Diff diff={"@@ -1 +1 @@\n"} />);
  expect(lines(container)).toEqual(["@@ -1 +1 @@"]);
  rerender(<Diff diff="" operation={{ kind: "add" }} />);
  expect(lines(container)).toEqual([]);
});

it.each(["panel", "conversation"])("keeps surviving files available after selecting a deletion in the %s", async (where) => {
  const { engine, panel } = await secondTurn();
  const source = where === "panel" ? panel : screen.getByRole("main");
  await userEvent.click(within(source).getByRole("button", { name: /remove\.txt/ }));
  await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
  await settle();
  expect(panel.querySelector(".panel-preview-pick")).toBeVisible();
  expect(engine.reads).toEqual([]);
  await userEvent.click(within(panel).getByRole("button", { name: "moved.txt" }));
  await settle();
  expect(engine.reads).toEqual(["/work/run/project/moved.txt"]);
});

it("keeps the move destination after an update and offers other files when the open file is deleted", async () => {
  const { engine, panel } = await secondTurn();
  await userEvent.click(within(panel).getByRole("button", { name: /edit.txt/ }));
  await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
  await settle();
  expect(engine.reads).toEqual(["/work/run/project/edit.txt"]);
  await later(engine);
  expect(panel.querySelector(".panel-preview-pick")).toBeVisible();
  expect(panel.querySelector(".panel-preview-pick")).not.toHaveTextContent("edit.txt");
  expect(engine.reads).toEqual(["/work/run/project/edit.txt"]);
  await userEvent.click(within(panel).getByRole("tab", { name: /Changes/ }));
  await userEvent.click(within(panel).getByRole("button", { name: /^move\.txt/ }));
  await userEvent.click(within(panel).getByRole("tab", { name: "Preview" }));
  await settle();
  expect(engine.reads).toEqual(["/work/run/project/edit.txt", "/work/run/project/moved.txt"]);
});

it("uses the current conversation when a host passes a file outside the listing", async () => {
  const data = engineData("file_change");
  const engine = new ReplayTransport(data);
  const control = { panel: { open: true, tab: "preview", file: "/other.txt" }, show() {}, toggle() {} };
  const { store } = await mount(engine.client, <PanelContext.Provider value={control}><RightPanel /></PanelContext.Provider>);
  await act(async () => void engine.play());
  await act(() => store.selectThread(data.reads.at(-1)!.view.summary.id));
  await settle();
  expect(engine.reads).toEqual(["/work/run/project/hello.txt"]);
});

it("keeps an unclassified FileDiff literal when a host spreads it or passes undefined", () => {
  const evt = engineData("patch_operations").events.find((e) => e.type === "pending");
  if (evt?.type !== "pending" || evt.request.request.kind !== "fileChange") throw new Error("missing approval");
  const { path, diff } = evt.request.request.files[0];
  const file = { path, diff };
  const { container, rerender } = render(<><Diff {...file} /><DiffStat {...file} /></>);
  expect(lines(container)).toEqual(["@@ -1 +1 @@", "--- old", "+++ new"]);
  expect(container.querySelector(".diff-stat")).toBeEmptyDOMElement();
  rerender(<Diff diff={diff} operation={undefined} />);
  expect(lines(container)).toEqual(["@@ -1 +1 @@", "--- old", "+++ new"]);
});
