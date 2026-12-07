// Reading a workflow's instructions, keeping the picker's list current, and telling same-name
// workflows apart, over the workflow the real engine found and read (the workflow_turn recording).
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Workflow } from "../engine/types";
import { EngineProvider, Store } from "../state/store";
import { mount, settle, testHost } from "../testing/render";
import { codexAccount, engineData, type EngineData, ReplayTransport } from "../testing/replay";
import { Composer } from "./composer/Composer";
import { PanelContext, usePanelState, type PanelControl, type PanelOptions } from "./panel";
import { RightPanel, type PanelTabSpec, type PanelView } from "./RightPanel";
import { StandardLayout } from "./StandardLayout";

const recorded = engineData("workflow_turn");
const own = recorded.workflows[0];
const library = "/library/library-v3.6.0/workflows";
const libraryEstimate: Workflow = { ...own, id: `${library}/estimate/WORKFLOW.md`, summary: "The Library's estimate.", source: library, path: `${library}/estimate/WORKFLOW.md` };
const libraryText = "---\nname: estimate\ndescription: 'The Library''s estimate.'\n---\n# Library estimate\nPrice each package.\n";

function recording(patch: Partial<EngineData> = {}) {
  return new ReplayTransport({ ...engineData("workflow_turn"), ...patch }, (s) => codexAccount(s, { state: "signedIn", email: "person@example.com", plan: null }));
}

/** The recording's project, before its thread starts, in the standard layout (or `ui`). */
async function inNewThread(engine = recording(), ui?: React.ReactNode) {
  const mounted = await mount(engine.client, ui);
  await act(async () => void engine.play((e) => e.type === "projects"));
  await act(async () => mounted.store.selectProject(mounted.store.get().model!.snapshot.projects[0].id));
  await settle();
  return { engine, ...mounted };
}

const openPicker = async () => {
  await userEvent.click(screen.getByRole("button", { name: /Workflow/ }));
  await settle();
  return screen.getByRole("group", { name: "Workflow" });
};
const panel = () => screen.getByRole("complementary", { name: "Side panel" });

/** An application's own layout, its panel state made above the `EngineProvider`. */
function CustomLayout({ store, options, tabs }: { store: Store; options?: PanelOptions; tabs?: PanelTabSpec[] }) {
  const control = usePanelState(undefined, options);
  return (
    <PanelContext.Provider value={control}>
      <EngineProvider store={store}>
        <Composer />
        {control.panel.open ? <RightPanel tabs={tabs} /> : <button onClick={control.toggle}>Open side panel</button>}
      </EngineProvider>
    </PanelContext.Provider>
  );
}

let errors: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  localStorage.clear();
  errors = vi.spyOn(console, "error");
});
afterEach(() => {
  expect(errors).not.toHaveBeenCalled();
  errors.mockRestore();
});

describe("a workflow's instructions", () => {
  it("are read from the picker in the Workflow tab, before the workflow is picked", async () => {
    await inNewThread();
    const menu = await openPicker();
    await userEvent.click(within(menu).getByRole("button", { name: "Read estimate (Project)" }));
    await settle();
    expect(screen.getByRole("tab", { name: "Workflow" })).toHaveAttribute("aria-selected", "true");
    expect(within(panel()).getByRole("heading", { name: "estimate", level: 2 })).toBeInTheDocument();
    expect(within(panel()).getByRole("heading", { name: "Estimate", level: 1 })).toBeInTheDocument();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();
    // Its front matter is the name and summary above it, not repeated as text.
    expect(panel().textContent).not.toContain("description:");
    expect(panel().textContent).not.toContain("---");
    expect(screen.queryByLabelText(`Remove ${own.name}`)).not.toBeInTheDocument();

    // Picking it still works.
    await userEvent.click(within(menu).getByRole("button", { name: /^estimate/ }));
    expect(screen.getByLabelText(`Remove ${own.name}`)).toBeInTheDocument();
  });

  it("are the thread's workflow in use in the Workflow tab", async () => {
    const engine = recording();
    const { store } = await mount(engine.client, <StandardLayout panel="workflow" />);
    await act(async () => void engine.play());
    await act(() => store.selectThread(store.get().model!.snapshot.threads[0].id));
    await settle();
    expect(within(panel()).getByRole("heading", { name: "estimate", level: 2 })).toBeInTheDocument();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();
  });

  it("open from the picked workflow's chip", async () => {
    await inNewThread();
    await userEvent.click(within(await openPicker()).getByRole("button", { name: /^estimate/ }));
    expect(screen.queryByRole("complementary", { name: "Side panel" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Read estimate" }));
    await settle();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();
  });

  it("say what went wrong when the engine refuses to read them", async () => {
    const engine = recording();
    engine.refuse.set("read_workflow", { kind: "notFound", what: `workflow ${own.id}` });
    await inNewThread(engine);
    await userEvent.click(within(await openPicker()).getByRole("button", { name: "Read estimate (Project)" }));
    await settle();
    expect(within(panel()).getByText(`Not found: workflow ${own.id}`)).toBeInTheDocument();
  });

  it("are not offered without a side panel", async () => {
    await inNewThread(recording(), <Composer />);
    const menu = await openPicker();
    expect(within(menu).getByRole("button", { name: /^estimate/ })).toBeInTheDocument();
    expect(within(menu).queryByRole("button", { name: /^Read/ })).not.toBeInTheDocument();
  });

  it("go back to the thread's workflow in use when another thread is selected", async () => {
    const engine = recording({ workflows: [own, libraryEstimate], instructions: { ...recorded.instructions, [libraryEstimate.id]: libraryText } });
    const { store } = await mount(engine.client);
    await act(async () => void engine.play());
    const project = store.get().model!.snapshot.projects[0].id;
    await act(async () => store.selectProject(project));
    await settle();
    await userEvent.click(within(await openPicker()).getByRole("button", { name: /^Read estimate \(library-v3/ }));
    await settle();
    expect(within(panel()).getByText("Price each package.")).toBeInTheDocument();
    await act(() => store.selectThread(store.get().model!.snapshot.threads[0].id));
    await settle();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();
  });

  it("opened in one thread are let go when another is selected with the panel closed", async () => {
    const engine = recording({ workflows: [own, libraryEstimate], instructions: { ...recorded.instructions, [libraryEstimate.id]: libraryText } });
    const { store } = await mount(engine.client);
    await act(async () => void engine.play());
    const project = store.get().model!.snapshot.projects[0].id;
    const thread = store.get().model!.snapshot.threads[0].id;
    const readLibrary = async () => {
      await userEvent.click(within(await openPicker()).getByRole("button", { name: /^Read estimate \(library-v3/ }));
      await settle();
      expect(within(panel()).getByText("Price each package.")).toBeInTheDocument();
      await userEvent.click(screen.getByRole("button", { name: "Close side panel" }));
    };
    const reopen = async () => {
      await userEvent.click(screen.getByRole("button", { name: "Side panel" }));
      await settle();
      expect(screen.getByRole("tab", { name: "Workflow" })).toHaveAttribute("aria-selected", "true");
      expect(within(panel()).queryByText("Price each package.")).not.toBeInTheDocument();
    };

    // Opened in the project's new thread; the recorded thread shows its own.
    await act(async () => store.selectProject(project));
    await settle();
    await readLibrary();
    await act(() => store.selectThread(thread));
    await settle();
    await reopen();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();

    // Opened in the recorded thread; the project's new thread has none.
    await readLibrary();
    await act(async () => store.selectProject(project));
    await settle();
    await reopen();
    expect(within(panel()).getByText("No workflow in this thread")).toBeInTheDocument();
  });

  it("are not offered where the side panel has no Workflow tab", async () => {
    const notes = [{ tab: "notes", label: "Notes", render: () => <p>Notes</p> }];
    await inNewThread(recording(), <StandardLayout panelTabs={notes} />);
    const menu = await openPicker();
    expect(within(menu).queryByRole("button", { name: /^Read/ })).not.toBeInTheDocument();
    await userEvent.click(within(menu).getByRole("button", { name: /^estimate/ }));
    expect(screen.getByLabelText(`Remove ${own.name}`)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Read estimate" })).not.toBeInTheDocument();
  });

  it("are not offered by an application's panel that shows files only", async () => {
    // A side panel made before workflows could be read: no workflow in its state or its view.
    const legacy: PanelControl = { panel: { open: false, tab: "notes", file: null }, show: () => {}, toggle: () => {} };
    const view: PanelView = { view: undefined, workflows: undefined, changes: [], file: null };
    expect(view.workflow).toBeUndefined();
    await inNewThread(
      recording(),
      <PanelContext.Provider value={legacy}>
        <Composer />
      </PanelContext.Provider>,
    );
    const menu = await openPicker();
    expect(within(menu).queryByRole("button", { name: /^Read/ })).not.toBeInTheDocument();
    await userEvent.click(within(menu).getByRole("button", { name: /^estimate/ }));
    expect(screen.queryByRole("button", { name: "Read estimate" })).not.toBeInTheDocument();
  });

  it("opened in one thread, by a panel made above the EngineProvider, are not shown in another", async () => {
    const engine = recording({ workflows: [own, libraryEstimate], instructions: { ...recorded.instructions, [libraryEstimate.id]: libraryText } });
    const store = new Store(engine.client, testHost);
    render(<CustomLayout store={store} />);
    await act(() => store.start());
    await act(async () => void engine.play());
    await act(() => store.selectThread(store.get().model!.snapshot.threads[0].id));
    await settle();
    await userEvent.click(within(await openPicker()).getByRole("button", { name: /^Read estimate \(library-v3/ }));
    await settle();
    expect(within(panel()).getByText("Price each package.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Close side panel" }));

    await act(async () => store.selectProject(store.get().model!.snapshot.projects[0].id));
    await settle();
    await userEvent.click(screen.getByRole("button", { name: "Open side panel" }));
    await settle();
    expect(screen.getByRole("tab", { name: "Workflow" })).toHaveAttribute("aria-selected", "true");
    expect(within(panel()).queryByText("Price each package.")).not.toBeInTheDocument();
    expect(within(panel()).getByText("No workflow in this thread")).toBeInTheDocument();
  });

  it("are not offered by a panel state made without a Workflow tab", async () => {
    const notes = [{ tab: "notes", label: "Notes", render: () => <p>Notes</p> }];
    const engine = recording();
    const store = new Store(engine.client, testHost);
    render(<CustomLayout store={store} tabs={notes} options={{ workflowTab: false }} />);
    await act(() => store.start());
    await act(async () => void engine.play((e) => e.type === "projects"));
    await act(async () => store.selectProject(store.get().model!.snapshot.projects[0].id));
    await settle();
    const menu = await openPicker();
    expect(within(menu).queryByRole("button", { name: /^Read/ })).not.toBeInTheDocument();
    await userEvent.click(within(menu).getByRole("button", { name: /^estimate/ }));
    expect(screen.getByLabelText(`Remove ${own.name}`)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Read estimate" })).not.toBeInTheDocument();
  });

  it("are read again each time Read is chosen, the latest read kept", async () => {
    const engine = recording();
    const original = engine.invoke.bind(engine);
    let holdNext = false;
    const held: (() => void)[] = [];
    const reads = vi.spyOn(engine, "invoke").mockImplementation(async (command, args) => {
      if (command !== "read_workflow" || !holdNext) return original(command, args);
      // This read answers with the text as it is now, but only once let go.
      holdNext = false;
      const answer = await original(command, args);
      await new Promise<void>((go) => held.push(go));
      return answer;
    });
    const readCount = () => reads.mock.calls.filter(([command]) => command === "read_workflow").length;
    const edit = (summary: string, step: string) => {
      engine.data.workflows = engine.data.workflows.map((w) => (w.id === own.id ? { ...w, summary } : w));
      engine.data.instructions[own.id] = recorded.instructions[own.id].replace("List the parts, then cost each.", step);
    };
    const readAgain = async () => {
      await userEvent.click(screen.getByRole("button", { name: /Workflow/ }));
      await userEvent.click(within(await openPicker()).getByRole("button", { name: "Read estimate (Project)" }));
      await settle();
    };

    await inNewThread(engine);
    await userEvent.click(within(await openPicker()).getByRole("button", { name: "Read estimate (Project)" }));
    await settle();
    expect(readCount()).toBe(1);
    expect(within(panel()).getByText("Estimate the work.")).toBeInTheDocument();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();

    // Its WORKFLOW.md changed on disk; the picker, opened again, lists the new summary.
    edit("Estimate the work, priced.", "List the parts, then price each.");
    await readAgain();
    expect(readCount()).toBe(2);
    expect(within(panel()).getByText("Estimate the work, priced.")).toBeInTheDocument();
    expect(within(panel()).getByText("List the parts, then price each.")).toBeInTheDocument();
    expect(within(panel()).queryByText("List the parts, then cost each.")).not.toBeInTheDocument();

    // A slow read, overtaken by a later one, does not replace it; until either answers, the
    // instructions read before stay shown.
    edit("Estimate the work, slowly.", "List the parts, slowly.");
    holdNext = true;
    await readAgain();
    expect(readCount()).toBe(3);
    expect(within(panel()).getByText("List the parts, then price each.")).toBeInTheDocument();
    edit("Estimate the work, lately.", "List the parts, lately.");
    await readAgain();
    expect(readCount()).toBe(4);
    expect(within(panel()).getByText("List the parts, lately.")).toBeInTheDocument();
    await act(async () => held.forEach((go) => go()));
    await settle();
    expect(within(panel()).getByText("Estimate the work, lately.")).toBeInTheDocument();
    expect(within(panel()).getByText("List the parts, lately.")).toBeInTheDocument();
    expect(within(panel()).queryByText("List the parts, slowly.")).not.toBeInTheDocument();
  });

  it("show the name and summary read with them, the picker left open across a change on disk", async () => {
    const engine = recording();
    const invoked = vi.spyOn(engine, "invoke");
    await inNewThread(engine);
    const menu = await openPicker();

    // Its WORKFLOW.md changes on disk while the picker, listed before, stays open.
    const changed = "---\nname: estimate-v2\ndescription: Estimate the work again.\n---\n# Estimate\nCost each part twice.\n";
    engine.data.workflows = engine.data.workflows.map((w) => (w.id === own.id ? { ...w, name: "estimate-v2", summary: "Estimate the work again." } : w));
    engine.data.instructions[own.id] = changed;
    const reads = () => invoked.mock.calls.filter(([command]) => command === "read_workflow").length;
    const lists = () => invoked.mock.calls.filter(([command]) => command === "workflows").length;
    const listed = lists();

    await userEvent.click(within(menu).getByRole("button", { name: "Read estimate (Project)" }));
    await settle();
    expect(reads()).toBe(1);
    expect(lists()).toBe(listed);
    // The picker still lists it as it was; the tab shows it as read.
    expect(within(menu).getByRole("button", { name: "Read estimate (Project)" })).toBeInTheDocument();
    expect(within(panel()).getByRole("heading", { name: "estimate-v2", level: 2 })).toBeInTheDocument();
    expect(within(panel()).getByText("Estimate the work again.")).toBeInTheDocument();
    expect(within(panel()).getByText("Cost each part twice.")).toBeInTheDocument();
    expect(within(panel()).getByText(own.path)).toBeInTheDocument();
    expect(within(panel()).queryByRole("heading", { name: "estimate", level: 2 })).not.toBeInTheDocument();
    expect(within(panel()).queryByText("Estimate the work.")).not.toBeInTheDocument();
    expect(within(panel()).queryByText("List the parts, then cost each.")).not.toBeInTheDocument();
  });

  it("leave the picker by Escape, back to its button", async () => {
    await inNewThread();
    await openPicker();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("group", { name: "Workflow" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Workflow/ })).toHaveFocus();
  });
});

describe("the picker's list", () => {
  it("is read again when the picker opens: a workflow added since shows", async () => {
    const { engine } = await inNewThread();
    expect(within(await openPicker()).queryByRole("button", { name: /^survey/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Workflow/ }));
    engine.data.workflows.push({ ...own, id: own.id.replace("estimate", "survey"), name: "survey", summary: "Survey the site." });
    expect(within(await openPicker()).getByRole("button", { name: /^survey/ })).toBeInTheDocument();
  });

  it("tells same-name workflows apart by their source, each read on its own", async () => {
    const engine = recording({ workflows: [libraryEstimate, own], instructions: { ...recorded.instructions, [libraryEstimate.id]: libraryText } });
    await inNewThread(engine);
    const menu = await openPicker();
    const rows = [...menu.querySelectorAll(".dropdown-row")];
    expect(rows.map((r) => r.querySelector(".dropdown-label")!.textContent)).toEqual(["estimatelibrary-v3.6.0", "estimateProject"]);
    expect(rows.map((r) => r.querySelector(".dropdown-detail")!.textContent)).toEqual(["The Library's estimate.", "Estimate the work."]);
    expect(rows[1].querySelector(".workflow-source--project")).not.toBeNull();
    expect(rows[0].querySelector(".workflow-source--project")).toBeNull();

    await userEvent.click(within(menu).getByRole("button", { name: "Read estimate (library-v3.6.0)" }));
    await settle();
    expect(within(panel()).getByText("Price each package.")).toBeInTheDocument();
    await userEvent.click(within(menu).getByRole("button", { name: "Read estimate (Project)" }));
    await settle();
    expect(within(panel()).getByText("List the parts, then cost each.")).toBeInTheDocument();

    // The project's, picked: the one sent.
    await userEvent.click(within(rows[1] as HTMLElement).getByRole("button", { name: /^estimate/ }));
    const picked = (await openPicker()).querySelectorAll(".dropdown-row .menu-item");
    expect([...picked].map((b) => b.getAttribute("aria-current"))).toEqual([null, "true"]);
  });
});
