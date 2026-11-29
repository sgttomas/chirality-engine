import { describe, expect, it } from "vitest";

import { FakeEngine } from "./engine";
import { bridge, libraryWorkflows } from "./fixtures";

describe("the fake engine's workflows", () => {
  it("gives each call its own copy", async () => {
    const one = new FakeEngine({ instant: true });
    const two = new FakeEngine({ instant: true });
    one.seedProject(bridge);
    two.seedProject(bridge);
    const id = libraryWorkflows[0].id;

    const doc = await one.readWorkflow(bridge.id, id);
    doc.workflow.name = "Changed";
    (await one.workflows(bridge.id))[0].name = "Changed too";

    expect((await two.readWorkflow(bridge.id, id)).workflow.name).toBe(libraryWorkflows[0].name);
    expect((await one.readWorkflow(bridge.id, id)).workflow.name).toBe(libraryWorkflows[0].name);
    expect(libraryWorkflows[0].name).toBe("Decompose a project");
  });
});
