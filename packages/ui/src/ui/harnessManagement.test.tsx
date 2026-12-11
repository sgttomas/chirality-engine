import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createEngineClient, type Transport } from "../engine/client";
import { engineCommands } from "../engine/commands";
import type { HarnessState } from "../engine/types";
import { harnessStates, readyInstall } from "../fake/harnesses";
import { FirstUse } from "./FirstUse";
import { Harnesses } from "./Harnesses";
import { fakeEngine, mount, settle } from "../testing/render";

beforeEach(() => localStorage.clear());

/** A fake engine (signed in with a project unless `bare`) whose harnesses start as given. */
function engineWith(harnesses: HarnessState[], options: { bare?: boolean; instant?: boolean } = {}) {
  const engine = fakeEngine({ bare: options.bare, instant: options.instant ?? true, pace: 0.02 });
  const snap = (engine as unknown as { snap: { harnesses: HarnessState[] } }).snap;
  snap.harnesses = harnesses;
  return engine;
}

const row = (name: string) => within(screen.getAllByRole("listitem").find((li) => li.textContent?.startsWith(name))!);
const openHarnesses = async () => {
  await userEvent.click(screen.getByRole("button", { name: /^Harnesses/ }));
  await settle();
  return within(screen.getByRole("dialog", { name: "Manage harnesses" }));
};

describe("installing from first use", () => {
  it("installs a managed harness, showing its progress", async () => {
    const engine = engineWith(harnessStates([]), { bare: true, instant: false });
    await mount(engine, <FirstUse />);
    await userEvent.click(screen.getByRole("button", { name: "Install Claude Code" }));
    await waitFor(() => expect(row("Claude Code").getByRole("status")).toHaveTextContent(/^Installing \d+%$/));
    expect(row("Claude Code").getByRole("button", { name: "Cancel Claude Code" })).toBeInTheDocument();
    await waitFor(() => expect(row("Claude Code").getByText("2.1.338")).toBeInTheDocument(), { timeout: 3000 });
    expect(screen.getByRole("button", { name: "Choose folder" })).toBeInTheDocument();
  });

  it("cancels an install, leaving the harness as it was", async () => {
    const engine = engineWith(harnessStates([]), { bare: true, instant: false });
    await mount(engine, <FirstUse />);
    await userEvent.click(screen.getByRole("button", { name: "Install Codex" }));
    await waitFor(() => expect(row("Codex").getByRole("status")).toBeInTheDocument());
    await userEvent.click(row("Codex").getByRole("button", { name: "Cancel Codex" }));
    await waitFor(() => expect(row("Codex").queryByRole("status")).not.toBeInTheDocument());
    expect(row("Codex").getByText("Not installed")).toBeInTheDocument();
    expect(row("Codex").getByRole("button", { name: "Install Codex" })).toBeInTheDocument();
  });

  it("updates or installs again a managed version too old to use", async () => {
    const tooOld = (updateAvailable: string | null) => ({ state: "incompatible" as const, version: "0.173.0", minimum: "0.174.0", path: "/harnesses/codex/0.173.0", updateAvailable, rollbackVersion: null });
    const engine = engineWith(harnessStates([], { codex: { install: tooOld(null) } }), { bare: true });
    const { unmount } = await mount(engine, <FirstUse />);
    expect(row("Codex").getByText("0.173.0, needs 0.174.0 or later")).toBeInTheDocument();
    await userEvent.click(row("Codex").getByRole("button", { name: "Install Codex" }));
    await waitFor(() => expect(row("Codex").getByText("0.175.0")).toBeInTheDocument());
    unmount();

    const known = engineWith(harnessStates([], { codex: { install: tooOld("0.175.0") } }), { bare: true });
    await mount(known, <FirstUse />);
    expect(row("Codex").queryByRole("button", { name: "Install Codex" })).not.toBeInTheDocument();
    expect(row("Codex").getByRole("button", { name: "Update Codex" })).toHaveTextContent("Update to 0.175.0");
  });

  it("shows why an install failed, with Install again", async () => {
    const engine = engineWith(harnessStates([], { codex: { operation: { state: "failed", message: "The release channel could not be reached." } } }), { bare: true });
    await mount(engine, <FirstUse />);
    expect(row("Codex").getByText("The release channel could not be reached.")).toBeInTheDocument();
    expect(row("Codex").getByRole("button", { name: "Install Codex" })).toBeInTheDocument();
  });
});

describe("the harnesses view", () => {
  it("is reached quietly from the navigator, marked once the workspace's own check finds an update", async () => {
    const engine = engineWith(harnessStates(["codex", "claudeCode"], { codex: { runtime: { state: "running" }, runningVersion: "0.174.0" } }));
    const check = vi.spyOn(engine, "checkHarnessUpdates");
    await mount(engine);
    expect(check).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText("Update available")).toBeInTheDocument();
    const view = await openHarnesses();
    expect(view.getByRole("button", { name: "Update Codex" })).toHaveTextContent("Update to 0.175.0");
  });

  it("checks quietly as the workspace opens only with a managed harness installed, and says nothing when it cannot", async () => {
    const engine = engineWith(harnessStates(["codex"]));
    const check = vi.spyOn(engine, "checkHarnessUpdates").mockRejectedValue({ kind: "invalid", message: "Update checks are turned off." });
    const { unmount } = await mount(engine);
    expect(check).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("Update checks are turned off.")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Update available")).not.toBeInTheDocument();
    unmount();

    const own = engineWith(harnessStates(["codex"], { codex: { managed: false } }));
    const none = vi.spyOn(own, "checkHarnessUpdates");
    await mount(own);
    expect(none).not.toHaveBeenCalled();
  });

  it("closes on Escape as soon as it is opened", async () => {
    const engine = engineWith(harnessStates(["codex"]));
    await mount(engine);
    await openHarnesses();
    expect(screen.getByRole("button", { name: /^Harnesses/ })).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Manage harnesses" })).not.toBeInTheDocument();
  });

  it("repairs or rolls back a managed version too old to use, with update checks off", async () => {
    const tooOld = { state: "incompatible" as const, version: "0.173.0", minimum: "0.174.0", path: "/harnesses/codex/0.173.0", updateAvailable: null, rollbackVersion: "0.174.0" };
    const engine = engineWith(harnessStates([], { codex: { install: tooOld } }));
    vi.spyOn(engine, "checkHarnessUpdates").mockRejectedValue({ kind: "invalid", message: "Update checks are turned off." });
    await mount(engine, <Harnesses />);
    expect(row("Codex").getByRole("button", { name: "Install Codex" })).toBeInTheDocument();
    await userEvent.click(row("Codex").getByRole("button", { name: "Roll back Codex" }));
    await settle();
    expect(row("Codex").getByText("0.174.0")).toBeInTheDocument();
    expect(row("Codex").queryByRole("button", { name: "Install Codex" })).not.toBeInTheDocument();
  });

  it("updates Codex, applies it, and rolls back", async () => {
    const engine = engineWith(harnessStates(["codex"], { codex: { runtime: { state: "running" }, runningVersion: "0.174.0" } }));
    await mount(engine);
    const view = await openHarnesses();
    await userEvent.click(view.getByRole("button", { name: "Update Codex" }));
    await settle();
    const codex = () => within(view.getAllByRole("listitem")[0]);
    await waitFor(() => expect(codex().getByText("0.175.0")).toBeInTheDocument());
    expect(codex().getByText("Running 0.174.0")).toBeInTheDocument();
    expect(codex().getByRole("button", { name: "Roll back Codex" })).toHaveTextContent("Roll back to 0.174.0");
    await userEvent.click(codex().getByRole("button", { name: "Apply Codex update" }));
    await settle();
    expect(codex().queryByRole("button", { name: "Apply Codex update" })).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Update available")).not.toBeInTheDocument();
    await userEvent.click(codex().getByRole("button", { name: "Roll back Codex" }));
    await settle();
    expect(codex().getByText("0.174.0")).toBeInTheDocument();
    expect(codex().getByRole("button", { name: "Apply Codex update" })).toBeInTheDocument();
  });

  it("offers no Install, Update or Roll back for a harness that is not managed", async () => {
    const own = { ...readyInstall("claudeCode"), updateAvailable: "2.1.338", rollbackVersion: "2.1.300" };
    const engine = engineWith(harnessStates([], { claudeCode: { managed: false, install: own }, antigravity: { managed: false } }));
    await mount(engine, <Harnesses />);
    for (const name of ["Antigravity", "Claude Code"]) expect(row(name).queryByRole("button")).not.toBeInTheDocument();
    expect(row("Codex").getByRole("button", { name: "Install Codex" })).toBeInTheDocument();
  });

  it("keeps the working version usable after an update fails", async () => {
    const engine = engineWith(harnessStates(["claudeCode"], { claudeCode: { operation: { state: "failed", message: "The download does not match its published checksum." } } }));
    const check = vi.spyOn(engine, "checkHarnessUpdates").mockResolvedValue();
    await mount(engine, <Harnesses />);
    expect(check).toHaveBeenCalledTimes(1);
    expect(row("Claude Code").getByText("2.1.337")).toBeInTheDocument();
    expect(row("Claude Code").getByText("The download does not match its published checksum.")).toBeInTheDocument();
    expect((await engine.snapshot()).harnesses[2].install.state).toBe("ready");
  });
});

describe("the client", () => {
  it("sends each harness command with the harness it names", async () => {
    const calls: [string, unknown][] = [];
    const transport: Transport = { invoke: async (command, args) => void calls.push([command, args]) as never, listen: async () => () => {} };
    const client = createEngineClient(transport);
    await client.checkHarnessUpdates();
    for (const call of [client.installHarness, client.updateHarness, client.cancelHarnessInstall, client.rollbackHarness, client.applyHarnessUpdate]) await call("codex");
    expect(calls).toEqual([
      ["check_harness_updates", undefined],
      ...["install_harness", "update_harness", "cancel_harness_install", "rollback_harness", "apply_harness_update"].map((c) => [c, { harness: "codex" }]),
    ]);
    expect(engineCommands).toHaveLength(27);
  });

  it("names the harness for every harness's account, thread and options", async () => {
    const calls: [string, unknown][] = [];
    const transport: Transport = { invoke: async (command, args) => void calls.push([command, args]) as never, listen: async () => () => {} };
    const client = createEngineClient(transport);
    const message = { text: "Go.", attachments: [], workflow: null, threads: [] };
    const settings = { access: "ask" as const, values: { model: "opus" } };
    await client.signIn("claudeCode");
    await client.cancelSignIn("claudeCode");
    await client.signOut("antigravity");
    await client.startThread("p", "claudeCode", message, settings);
    await client.harnessOptions("p", "antigravity", null, settings);
    await client.send("t", message, settings);
    expect(calls).toEqual([
      ["sign_in", { harness: "claudeCode" }],
      ["cancel_sign_in", { harness: "claudeCode" }],
      ["sign_out", { harness: "antigravity" }],
      ["start_thread", { project: "p", harness: "claudeCode", message, settings }],
      ["harness_options", { project: "p", harness: "antigravity", thread: null, settings }],
      ["send", { thread: "t", message, settings }],
    ]);
  });

  it("stops one subagent of a thread by its supplier's id", async () => {
    const calls: [string, unknown][] = [];
    const transport: Transport = { invoke: async (command, args) => void calls.push([command, args]) as never, listen: async () => () => {} };
    await createEngineClient(transport).stopSubagent("t", "a7de76fa10f78a90c");
    expect(calls).toEqual([["stop_subagent", { thread: "t", subagent: "a7de76fa10f78a90c" }]]);
    const engine = fakeEngine();
    await expect(engine.stopSubagent("missing")).rejects.toEqual({ kind: "notFound", what: "thread missing" });
    const project = (await engine.snapshot()).projects[0].id;
    const thread = await engine.startThread(project, "codex", { text: "Go.", attachments: [], workflow: null, threads: [] }, { access: "ask", values: {} });
    const refused = { kind: "unsupported", harness: "codex", action: "stopSubagent", message: "Codex does not offer stop-subagent." };
    await expect(engine.stopSubagent(thread)).rejects.toEqual(refused);
  });
});
