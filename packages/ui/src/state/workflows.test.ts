// The store keeps each project's workflows current, over the workflows the real engine found
// (the workflow_turn recording).
import { describe, expect, it } from "vitest";

import type { Workflow } from "../engine/types";
import { testHost } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";
import { withoutFrontMatter } from "./selectors";
import { Store } from "./store";

const recorded = () => engineData("workflow_turn");

/** A recording whose `workflows` answers are held until released, and counted. */
function held() {
  const engine = new ReplayTransport(recorded());
  const asked: (() => void)[] = [];
  const workflows = engine.client.workflows;
  engine.client.workflows = (project) => new Promise<Workflow[]>((resolve, reject) => asked.push(() => workflows(project).then(resolve, reject)));
  return { engine, asked, store: new Store(engine.client, testHost) };
}

async function started(store: Store, engine: ReplayTransport) {
  await store.start();
  engine.play((e) => e.type === "projects");
  return store.get().model!.snapshot.projects[0].id;
}

describe("a project's workflows", () => {
  it("are read again when asked, one read at a time, keeping the list read before meanwhile", async () => {
    const { engine, asked, store } = held();
    const project = await started(store, engine);
    const first = store.refreshWorkflows(project);
    expect(store.refreshWorkflows(project)).toBe(first);
    expect(asked).toHaveLength(1);
    asked.shift()!();
    await first;
    expect(store.get().workflows[project].map((w) => w.name)).toEqual(["estimate"]);

    const added: Workflow = { ...engine.data.workflows[0], id: "/work/run/project/.chirality/workflows/survey/WORKFLOW.md", name: "survey" };
    engine.data.workflows.push(added);
    const again = store.refreshWorkflows(project);
    void store.refreshWorkflows(project);
    expect(asked).toHaveLength(1);
    expect(store.get().workflows[project].map((w) => w.name)).toEqual(["estimate"]);
    asked.shift()!();
    await again;
    expect(store.get().workflows[project].map((w) => w.name)).toEqual(["estimate", "survey"]);
  });

  it("are read again when a project or thread is selected: one added after a start with none shows", async () => {
    const engine = new ReplayTransport({ ...recorded(), workflows: [] });
    const store = new Store(engine.client, testHost);
    await store.start();
    engine.play((e) => e.type === "thread");
    const project = store.get().model!.snapshot.projects[0].id;
    const thread = store.get().model!.snapshot.threads[0].id;
    store.selectProject(project);
    await new Promise((r) => setTimeout(r, 0));
    expect(store.get().workflows[project]).toEqual([]);

    engine.data.workflows = recorded().workflows;
    store.selectProject(project);
    await new Promise((r) => setTimeout(r, 0));
    expect(store.get().workflows[project].map((w) => w.name)).toEqual(["estimate"]);

    engine.data.workflows = [];
    await store.selectThread(thread);
    await new Promise((r) => setTimeout(r, 0));
    expect(store.get().workflows[project]).toEqual([]);
  });

  it("are loaded once by loadWorkflows", async () => {
    const { engine, asked, store } = held();
    const project = await started(store, engine);
    const load = store.loadWorkflows(project);
    asked.shift()!();
    await load;
    await store.loadWorkflows(project);
    expect(asked).toHaveLength(0);
  });

  it("read after the store is disposed are dropped", async () => {
    const { engine, asked, store } = held();
    const project = await started(store, engine);
    const read = store.refreshWorkflows(project);
    store.dispose();
    asked.shift()!();
    await read;
    expect(store.get().workflows[project]).toBeUndefined();
  });

  it("asked of a client that throws instead of rejecting show its error; dropped after a dispose, and a start since", async () => {
    const thrown = { kind: "invalid", message: "thrown" };
    {
      const { engine, store } = held();
      const project = await started(store, engine);
      engine.client.workflows = () => {
        throw thrown;
      };
      await expect(store.refreshWorkflows(project)).resolves.toBeUndefined();
      expect(store.get().error).toBe("thrown");
      expect(store.get().workflows[project]).toBeUndefined();
    }
    for (const restart of [false, true]) {
      const { engine, store } = held();
      const project = await started(store, engine);
      engine.client.workflows = () => {
        throw thrown;
      };
      const before = store.get();
      const read = store.refreshWorkflows(project);
      store.dispose();
      if (restart) await store.start();
      await read;
      expect(store.get().error).toBe(before.error);
      expect(store.get().workflows).toBe(before.workflows);
    }
  });

  it("read before a dispose and a start since leave the list and the error be", async () => {
    for (const ends of ["fails", "succeeds"] as const) {
      const { engine, asked, store } = held();
      const project = await started(store, engine);
      const stale = store.refreshWorkflows(project);
      store.dispose();
      await store.start();

      const fresh = store.refreshWorkflows(project);
      asked[1]();
      await fresh;
      await store.attempt(() => Promise.reject({ kind: "invalid", message: "newer" }));
      const before = store.get();

      if (ends === "fails") engine.refuse.set("workflows", { kind: "invalid", message: "stale" });
      else engine.data.workflows = [{ ...engine.data.workflows[0], name: "stale" }];
      asked[0]();
      await stale;
      expect(store.get().error).toBe("newer");
      expect(store.get().workflows).toBe(before.workflows);
      expect(store.get().workflows[project].map((w) => w.name)).toEqual(["estimate"]);
    }
  });
});

describe("a workflow's instructions", () => {
  const body = "# Estimate\nList the parts, then cost each.\n";

  it("are its WORKFLOW.md without the front matter", () => {
    expect(withoutFrontMatter(recorded().instructions[recorded().workflows[0].id])).toBe(body);
    expect(withoutFrontMatter(`---\r\nname: estimate\r\n---\r\n\r\n${body}`)).toBe(body);
    expect(withoutFrontMatter(`---\n---\n${body}`)).toBe(body);
    // Delimiters with spaces around them, as the engine reads them.
    expect(withoutFrontMatter(` --- \nname: estimate\n  ---\n${body}`)).toBe(body);
  });

  it("of a project's own workflow are read only for that project, not a project around it", async () => {
    const data = recorded();
    const parent = data.after.projects[0];
    const child = { ...parent, id: "project-child", name: "child", path: `${parent.path}/child` };
    const nested: Workflow = { ...data.workflows[0], id: `${child.path}/.chirality/workflows/survey/WORKFLOW.md`, path: `${child.path}/.chirality/workflows/survey/WORKFLOW.md`, name: "survey" };
    const engine = new ReplayTransport({
      ...data,
      after: { ...data.after, projects: [parent, child] },
      workflows: [...data.workflows, nested],
      instructions: { ...data.instructions, [nested.id]: "# Survey\n" },
    });
    await expect(engine.client.readWorkflow(child.id, nested.id)).resolves.toEqual({ workflow: nested, body: "# Survey\n" });
    await expect(engine.client.readWorkflow(parent.id, nested.id)).rejects.toMatchObject({ kind: "notFound" });
    await expect(engine.client.readWorkflow(parent.id, data.workflows[0].id)).resolves.toEqual({ workflow: data.workflows[0], body: data.instructions[data.workflows[0].id] });
    await expect(engine.client.readWorkflow(child.id, data.workflows[0].id)).rejects.toMatchObject({ kind: "notFound" });
  });

  it("are the whole file without front matter, or with a block left open", () => {
    expect(withoutFrontMatter(body)).toBe(body);
    expect(withoutFrontMatter(`Intro\n---\nname: x\n---\n`)).toBe(`Intro\n---\nname: x\n---\n`);
    expect(withoutFrontMatter(`---\nname: x\n${body}`)).toBe(`---\nname: x\n${body}`);
  });
});
