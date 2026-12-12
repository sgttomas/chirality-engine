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

describe("the fake engine's harnesses", () => {
  it("keeps each account on its harness and only signs out of Codex", async () => {
    const engine = new FakeEngine({ instant: true, harnesses: ["codex", "claudeCode"] });
    const told: string[] = [];
    await engine.subscribe((n) => n.event.type === "harness" && told.push(n.event.state.account.state));
    await engine.signIn("codex");
    await engine.signOut("codex");
    await engine.cancelSignIn("codex");
    expect(told).toEqual(["signingIn", "signedIn", "signedOut", "signedOut"]);
    await engine.signIn("claudeCode");
    expect(told.slice(-2)).toEqual(["browserSignIn", "signedIn"]);
    await expect(engine.signOut("claudeCode")).rejects.toEqual({ kind: "invalid", message: "This action is unavailable for this harness." });
    expect((await engine.snapshot()).harnesses.map((h) => h.account.state)).toEqual(["signedOut", "unknown", "signedIn"]);
  });

  it("offers Codex's models and the chosen model's levels, and nothing on another harness", async () => {
    const engine = new FakeEngine({ instant: true });
    const current = async (values: Record<string, string> = {}) =>
      (await engine.harnessOptions(bridge.id, "codex", null, { access: "ask", values })).map((o) => [o.id, o.current, o.choices.length]);
    expect(await current()).toEqual([["model", "gpt-5.5", 3], ["effort", "medium", 4]]);
    expect(await current({ model: "gpt-5.5-mini", effort: "high" })).toEqual([["model", "gpt-5.5-mini", 3], ["effort", "high", 3]]);
    expect(await current({ model: "gpt-5.5-mini", effort: "xhigh" })).toEqual([["model", "gpt-5.5-mini", 3], ["effort", "low", 3]]);
    await expect(engine.harnessOptions(bridge.id, "antigravity", null)).rejects.toMatchObject({ kind: "invalid" });
  });

  it("starts a thread on the harness named, with its settings", async () => {
    const engine = new FakeEngine({ instant: true });
    engine.seedProject(bridge);
    const settings = { access: "fullAccess" as const, values: { model: "gpt-5.5" } };
    const thread = await engine.startThread(bridge.id, "codex", { text: "Go.", attachments: [], workflow: null, threads: [] }, settings);
    const summary = (await engine.snapshot()).threads.find((t) => t.id === thread)!;
    expect([summary.harness, summary.settings]).toEqual(["codex", settings]);
  });
});
