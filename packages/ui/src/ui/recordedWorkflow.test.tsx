import { act, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { StandardLayout, workflowInUse } from "../index";
import { mount, settle } from "../testing/render";
import { codexAccount, engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

async function reopen(engine: ReplayTransport) {
  const { store, container } = await mount(engine.client, <StandardLayout panel="workflow" />);
  await act(async () => void engine.play());
  const thread = engine.data.after.threads[0];
  await act(() => store.selectThread(thread.id));
  await settle();
  const view = store.get().model!.views[thread.id];
  const panel = screen.getByRole("complementary", { name: "Side panel" });
  return { store, view, project: thread.project, panel, container };
}

it.each(["claudeCode", "antigravity"])("preserves the %s message's recorded path when only a namesake remains", async (harness) => {
  const data = engineData(harness);
  const [picked] = data.workflows;
  const path = `/library/workflows/${picked.name}/WORKFLOW.md`;
  const namesake = { ...picked, id: path, path, source: "/library/workflows" };
  data.workflows = [namesake];
  data.instructions = { [path]: data.instructions[picked.id] };
  const engine = new ReplayTransport(data);
  const read = vi.spyOn(engine.client, "readWorkflow");
  const { view, panel, container } = await reopen(engine);
  const user = view.turns[0].items.find((i) => i.body.kind === "userMessage");
  expect(user?.body).toMatchObject({ workflow: picked.id, attachments: [], threads: [] });
  expect(workflowInUse(view, data.workflows)).toBeUndefined();
  const chip = container.querySelector(".msg-user .chip--workflow");
  expect(chip).toHaveTextContent(picked.name);
  expect(chip).toHaveAttribute("title", picked.id);
  expect(panel.querySelector(".panel-workflow-path")?.textContent).toBe(picked.id);
  expect(panel.querySelector(".panel-workflow-source, .md")).toBeNull();
  expect(read).not.toHaveBeenCalled();
});

it("keeps an omitted workflow distinct from an unavailable one", async () => {
  const data = engineData("text_turn");
  const engine = new ReplayTransport(data, (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const { view, panel, container } = await reopen(engine);
  expect(workflowInUse(view, data.workflows)).toBeUndefined();
  expect(container.querySelector(".msg-user")).not.toBeNull();
  expect(container.querySelector(".chip--workflow")).toBeNull();
  expect(panel.querySelector(".panel-empty")).not.toBeNull();
  expect(panel.querySelector(".panel-workflow-path")).toBeNull();
});

it("drops the document while the workflow is unlisted and reads the exact choice again when it returns", async () => {
  const data = engineData("workflow_turn");
  const [picked] = data.workflows;
  const engine = new ReplayTransport(data, (s) => codexAccount(s, { state: "signedIn", email: null, plan: null }));
  const read = vi.spyOn(engine.client, "readWorkflow");
  const { view, store, panel, project } = await reopen(engine);
  expect(workflowInUse(view, data.workflows)).toEqual(picked);
  expect(panel.querySelector(".md")).not.toBeNull();
  data.workflows = [];
  await act(() => store.refreshWorkflows(project));
  expect(panel.querySelector(".panel-workflow-path")).toHaveTextContent(picked.path);
  expect(panel.querySelector(".md")).toBeNull();
  expect(read).toHaveBeenCalledTimes(1);
  data.workflows = [picked];
  await act(() => store.refreshWorkflows(project));
  await settle();
  expect(read).toHaveBeenCalledTimes(2);
  expect(read).toHaveBeenLastCalledWith(project, picked.id);
  expect(panel.querySelector(".md")).not.toBeNull();
});

it("keeps a late read from repopulating a removed workflow", async () => {
  const data = engineData("claudeCode");
  const [picked] = data.workflows;
  const engine = new ReplayTransport(data);
  const read = engine.client.readWorkflow;
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  const reads = vi.spyOn(engine.client, "readWorkflow").mockImplementationOnce(async (project, id) => {
    const document = await read(project, id);
    await held;
    return document;
  });
  const { store, project, panel } = await reopen(engine);
  expect(reads).toHaveBeenCalledWith(project, picked.id);
  data.workflows = [];
  await act(() => store.refreshWorkflows(project));
  await act(async () => release());
  await settle();
  expect(panel.querySelector(".panel-workflow-path")?.textContent).toBe(picked.id);
  expect(panel.querySelector(".panel-workflow-source, .md")).toBeNull();
});
