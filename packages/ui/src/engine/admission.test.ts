import { describe, expect, it } from "vitest";

import { FakeEngine } from "../fake/engine";
import { bridge } from "../fake/fixtures";
import { engineData, ReplayTransport } from "../testing/replay";
import type { Message, TurnSettings } from "./types";

const message: Message = { text: "Continue.", attachments: [], workflow: null, threads: [] };
const settings: TurnSettings = { access: "fullAccess", values: {} };

describe("conditional starts", () => {
  it("names the turn the fake actually ran and leaves a declined input out of it", async () => {
    const engine = new FakeEngine({ instant: true });
    engine.seedProject(bridge);
    const thread = await engine.startThread(bridge.id, "codex", message, settings);
    await engine.settled(thread);
    const next = { ...message, text: "Write the scope." };
    const held = engine.stopAtMark("streamed");
    const first = await engine.tryStartTurn(bridge.id, thread, next, settings);
    await held;
    const before = await engine.snapshot();
    expect(await engine.tryStartTurn(bridge.id, thread, message, settings)).toEqual({ kind: "notIdle" });
    expect(await engine.snapshot()).toEqual(before);
    engine.release(thread);
    await engine.settled(thread);
    const second = await engine.tryStartTurn(bridge.id, thread, next, settings);
    await engine.settled(thread);
    const { turns } = await engine.readThread(thread);
    expect(turns).toHaveLength(3);
    expect(first).toEqual({ kind: "accepted", turn: turns[1].id });
    expect(second).toEqual({ kind: "accepted", turn: turns[2].id });
    expect(second).not.toEqual(first);
    expect(turns[1].items.filter((i) => i.body.kind === "userMessage")).toHaveLength(1);
  });

  it("rejects another project, a subagent and a removed project even with a cached thread", async () => {
    const engine = new FakeEngine({ instant: true });
    engine.seedProject(bridge);
    const other = await engine.addProject("/work/other");
    const thread = await engine.startThread(bridge.id, "codex", { ...message, text: "Run two checks in parallel." }, settings);
    await engine.settled(thread);
    const child = (await engine.snapshot()).threads.find((t) => t.subagent?.parent === thread)!;
    const submit = (project: string, id: string) => engine.tryStartTurn(project, id, message, settings);
    await expect(submit(other.id, thread)).rejects.toMatchObject({ kind: "notFound" });
    await expect(submit(bridge.id, child.id)).rejects.toMatchObject({ kind: "invalid" });
    await engine.removeProject(bridge.id);
    await expect(submit(bridge.id, thread)).rejects.toMatchObject({ kind: "notFound" });
    await expect(submit(other.id, "absent")).rejects.toMatchObject({ kind: "notFound" });
  });

  it("checks session selections and unsupported inputs before issuing a fake prompt", async () => {
    const engine = new FakeEngine({ instant: true, harnesses: ["claudeCode"] });
    engine.seedProject(bridge);
    const full = { ...settings, values: { permissionMode: "bypassPermissions", model: "selected" } };
    const published: TurnSettings[] = [];
    await engine.subscribe(({ event }) => {
      if (event.type === "thread" && event.thread.settings) published.push(event.thread.settings);
    });
    const thread = await engine.startThread(bridge.id, "claudeCode", message, full);
    await engine.settled(thread);
    const start = (values: TurnSettings, input = message) => engine.tryStartTurn(bridge.id, thread, input, values);
    await expect(start(full, { ...message, attachments: [{ kind: "file", path: "/work/note" }] })).rejects.toMatchObject({ action: "attach" });
    await expect(start(full, { ...message, threads: [{ thread, title: null }] })).rejects.toMatchObject({ action: "mention" });
    expect(await start(settings)).toEqual({ kind: "needsPreparation" });
    expect(await start({ ...full, values: { ...full.values, model: "other" } })).toEqual({ kind: "needsPreparation" });
    expect((await engine.readThread(thread)).turns).toHaveLength(1);
    expect((await start(full)).kind).toBe("accepted");
    await engine.settled(thread);
    expect(published.length).toBeGreaterThan(0);
    for (const saved of published) expect(saved).toEqual({ access: "unknown", values: { model: "selected" } });
    expect((await engine.readThread(thread)).summary.settings).toEqual(published[0]);
    expect((await engine.harnessOptions(bridge.id, "claudeCode", thread)).find((o) => o.id === "permissionMode")?.current).toBe("bypassPermissions");
    await engine.send(thread, message, settings);
    await engine.settled(thread);
    expect((await start(full)).kind).toBe("needsPreparation");
    await engine.harnessOptions(bridge.id, "claudeCode", thread, full);
    expect((await start(full)).kind).toBe("accepted");
    await engine.settled(thread);
  });

  it.each(["claudeCode", "antigravity"] as const)("can prepare a withheld %s request and offer it again", async (harness) => {
    const engine = new FakeEngine({ instant: true, harnesses: [harness] });
    engine.seedProject(bridge);
    const thread = await engine.startThread(bridge.id, harness, message, { access: "unknown", values: { model: "first" } });
    await engine.settled(thread);
    const mode = harness === "claudeCode" ? "permissionMode" : "mode";
    const target: TurnSettings = { access: "unknown", values: { model: "second", [mode]: "plan" } };
    const offer = () => engine.tryStartTurn(bridge.id, thread, { ...message, text: "Write the scope." }, target);
    const original = await engine.readThread(thread);
    expect((await offer()).kind).toBe("needsPreparation");
    await expect(engine.harnessOptions("wrong", harness, thread, target)).rejects.toMatchObject({ kind: "notFound" });
    const foreign = harness === "claudeCode" ? "mode" : "permissionMode";
    await expect(engine.harnessOptions(bridge.id, harness, thread, { access: "unknown", values: { [foreign]: "plan" } })).rejects.toMatchObject({ kind: "invalid" });
    expect(await engine.readThread(thread)).toEqual(original);
    const options = await engine.harnessOptions(bridge.id, harness, thread, target);
    expect(Object.fromEntries(options.map((o) => [o.id, o.current]))).toMatchObject(target.values);
    expect((await engine.readThread(thread)).summary.settings).toEqual(target);
    const held = engine.stopAtMark("streamed");
    expect((await offer()).kind).toBe("accepted");
    await held;
    await expect(engine.harnessOptions(bridge.id, harness, thread, settings)).rejects.toMatchObject({ kind: "invalid" });
    await engine.interrupt(thread);
    await engine.settled(thread);
    expect((await engine.readThread(thread)).turns).toHaveLength(2);
  });

  it("never infers conditional acceptance from missing data or an ordinary recorded turn", async () => {
    const data = engineData("text_turn");
    const replay = new ReplayTransport(data);
    const { project, id, settings: original } = data.reads[0].view.summary;
    const user = data.reads[0].view.turns.flatMap((t) => t.items).find((i) => i.body.kind === "userMessage")?.body;
    if (user?.kind !== "userMessage" || !original) throw new Error("missing recorded input");
    const ask = () => replay.client.tryStartTurn(project, id, user, original);
    await expect(ask()).rejects.toMatchObject({ kind: "invalid" });
    replay.play();
    await expect(ask()).rejects.toMatchObject({ kind: "invalid" });
    expect(replay.sent).toEqual([]);
  });
});
