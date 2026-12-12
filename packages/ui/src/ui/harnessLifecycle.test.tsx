import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EngineCommand } from "../engine/commands";
import type { Harness, HarnessState, Snapshot } from "../engine/types";
import { harnessNames, harnessState } from "../state/harness";
import { mount } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";
import { FirstUse } from "./FirstUse";
import { HarnessActions, Harnesses } from "./Harnesses";

beforeEach(() => localStorage.clear());

it("lets a host limit actions to installation and repair", async () => {
  const engine = new ReplayTransport(engineData("codex_lifecycle"));
  const pending = engine.data.events.find((e) => e.type === "harness" && e.state.pendingRestart);
  if (pending?.type !== "harness") throw new Error("Missing pending restart");
  await mount(engine.client, <HarnessActions state={pending.state} installOnly />);
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
  expect(engine.harnessCalls).toEqual([]);
});

function manager(engine: ReplayTransport, harness: Harness, checkTurn?: () => void) {
  const name = harnessNames[harness];
  const list = () => within(screen.getByRole("list", { name: "Harnesses" }));
  const row = () => within(list().getByText(name).closest("li")!);
  const button = (action: string) => row().getByRole("button", { name: action });
  async function press(action: string, command: EngineCommand) {
    const before = engine.harnessCalls.length;
    await userEvent.click(button(action));
    expect(engine.harnessCalls.slice(before)).toEqual([{ command, harness }]);
  }

  async function advance(until: (state: HarnessState) => boolean = () => true) {
    const event = await act(async () => engine.play((e) => e.type === "harness" && e.state.harness === harness && until(e.state)));
    if (event?.type !== "harness") throw new Error(`Missing harness event for ${harness}`);
    const state = event.state;
    const { install, operation } = state;
    if (install.state === "ready") expect(row().getByText(install.version)).toBeVisible();
    if (install.state === "incompatible") {
      expect(row().getByText((text) => text.includes(install.version) && text.includes(state.minimumVersion))).toBeVisible();
    }
    if (operation?.state === "failed") expect(row().getByText(operation.message)).toBeVisible();
    if (harness === "codex" && state.pendingRestart) {
      expect(row().getByText((text, node) => node?.tagName === "SPAN" && text.includes(state.runningVersion!))).toBeVisible();
      expect(button(`Apply ${name} update`)).toBeVisible();
    } else {
      expect(list().queryByRole("button", { name: /^Apply / })).not.toBeInTheDocument();
    }
    checkTurn?.();
    return state;
  }

  async function cancel(kind: "installing" | "updating") {
    await advance(({ operation }) => operation?.state === kind && operation.total !== null && operation.bytes === 0);
    expect(row().getByRole("status")).toHaveTextContent(/\b0%/);
    const partial = await advance(({ operation }) => operation?.state === kind && operation.bytes > 0);
    expect(row().getByRole("status")).toHaveTextContent("50%");
    expect(row().getAllByRole("button")).toHaveLength(1);
    await press(`Cancel ${name}`, "cancel_harness_install");
    const cancelled = await advance();
    expect(cancelled.install).toEqual(partial.install);
    expect(cancelled.operation).toBeNull();
    expect(row().queryByRole("status")).not.toBeInTheDocument();
    return cancelled;
  }
  return { row, press, advance, cancel };
}

describe.each(["codex", "claudeCode", "antigravity"] as const)("%s managed releases", (harness) => {
  const name = harnessNames[harness];
  const install = `Install ${name}`;
  const update = `Update ${name}`;
  const rollback = `Roll back ${name}`;

  describe.each([FirstUse, Harnesses].map((Part) => ({ name: Part.name, Part })))("$name", ({ Part }) => {
    it("cancels the first download, retries after failure and offers the available repair", async () => {
      const engine = new ReplayTransport(engineData(`${harness}_lifecycle`));
      const { store } = await mount(engine.client, <Part />);
      expect(engine.harnessCalls.map((c) => c.command)).toEqual(Part === FirstUse ? [] : ["check_harness_updates"]);
      const { row, press, advance, cancel } = manager(engine, harness);
      const initial = harnessState(engine.data.before, harness)!;
      expect(initial).toMatchObject({ managed: true, install: { state: "notInstalled" } });
      expect(row().getAllByRole("button")).toHaveLength(1);
      await press(install, "install_harness");
      await cancel("installing");
      expect(harnessState(store.get().model!.snapshot, harness)).toEqual(initial);
      expect(row().getAllByRole("button")).toHaveLength(1);
      await press(install, "install_harness");
      const failed = await advance();
      if (failed.operation?.state !== "failed") throw new Error("Missing install failure");
      await press(install, "install_harness");
      const ready = await advance();
      expect(ready.install.state).toBe("ready");
      expect(row().queryByText(failed.operation.message)).not.toBeInTheDocument();
      expect(row().queryByRole("button", { name: install })).not.toBeInTheDocument();
      if (Part === FirstUse) {
        if (harness === "codex") expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
        else {
          expect(screen.queryByRole("button", { name: "Sign in" })).not.toBeInTheDocument();
          expect(screen.getByRole("button", { name: "Choose folder" })).toBeEnabled();
        }
      }

      await advance((s) => s.install.state === "incompatible" && !s.install.updateAvailable);
      expect(row().getByRole("button", { name: install })).toBeEnabled();
      expect(row().queryByRole("button", { name: update })).not.toBeInTheDocument();
      await advance((s) => s.install.state === "incompatible" && !!s.install.updateAvailable);
      expect(row().queryByRole("button", { name: install })).not.toBeInTheDocument();
      await press(update, "update_harness");
      const repaired = await advance();
      if (repaired.install.state !== "ready" || !repaired.install.rollbackVersion) throw new Error("Missing previous version");
      const previous = row().getByRole("button", { name: rollback });
      expect(previous).toHaveTextContent(repaired.install.rollbackVersion);
      expect(previous).toBeDisabled();
      const calls = engine.harnessCalls.length;
      await userEvent.click(previous);
      expect(engine.harnessCalls).toHaveLength(calls);

      // The engine recording attempts that rollback directly, outside the UI.
      const refused = await advance();
      expect(refused.install).toEqual(repaired.install);
      if (refused.operation?.state !== "failed") throw new Error("Missing rollback failure");
      await advance();
      expect(row().queryByText(refused.operation.message)).not.toBeInTheDocument();
    });

    if (harness === "codex") {
      it("applies the pending version before the first project, including after rollback", async () => {
        const engine = new ReplayTransport(engineData("codex_lifecycle"));
        const { store } = await mount(engine.client, <Part />);
        const { advance, press } = manager(engine, harness);
        for (let i = 0; i < 2; i++) {
          const pending = await advance((s) => s.pendingRestart);
          if (pending.install.state !== "ready") throw new Error("Missing active version");
          const active = pending.install.version;
          expect(pending.runningVersion).not.toBe(active);
          expect(store.get().project).toBeNull();
          expect(screen.getByRole("button", { name: `Apply ${name} update` })).toBeEnabled();
          await press(`Apply ${name} update`, "apply_harness_update");
          const applied = await advance((s) => s.runningVersion === active);
          expect(applied.pendingRestart).toBe(false);
          expect(applied.install).toEqual(pending.install);
        }
      });
    }
  });

  it("keeps the running turn and Stop through cancellation, update failure, promotion and rollback", async () => {
    const engine = new ReplayTransport(engineData(`${harness}_restart`));
    const { store } = await mount(engine.client);
    const thread = engine.data.reads[0].view.summary.id;
    await act(async () => void engine.play((e) => e.type === "turnEnded"));
    await act(() => store.selectThread(thread));
    const held = await act(async () => engine.play((e) => e.type === "itemDelta" && e.kind === "agentMessage"));
    if (held?.type !== "itemDelta") throw new Error("Missing streaming turn");
    const view = () => store.get().model!.views[thread];
    const before = structuredClone(view());
    expect(before.turns.at(-1)).toMatchObject({ id: held.turn, state: { state: "running" } });
    const stillRunning = () => {
      expect(store.get().thread).toBe(thread);
      expect(view()).toEqual(before);
      expect(screen.getByRole("button", { current: "page" })).toHaveTextContent(before.summary.title!);
      expect(screen.getByText(held.text)).toBeVisible();
      expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
    };
    stillRunning();
    await userEvent.click(screen.getByRole("button", { name: /^Harnesses/ }));
    const { row, press, advance, cancel } = manager(engine, harness, stillRunning);
    const { install: original } = await advance();
    if (original.state !== "ready" || !original.updateAvailable) throw new Error("Missing update");
    expect(row().getByRole("button", { name: update })).toHaveTextContent(original.updateAvailable);
    await press(update, "update_harness");
    expect((await cancel("updating")).install).toEqual(original);

    await press(update, "update_harness");
    const failed = await advance((s) => s.operation?.state === "failed");
    if (failed.operation?.state !== "failed") throw new Error("Missing update failure");
    expect(failed.install).toEqual(original);
    await press(update, "update_harness");
    const promoted = await advance();
    expect(promoted.install).toMatchObject({ state: "ready", version: original.updateAvailable, rollbackVersion: original.version });
    expect(row().queryByText(failed.operation.message)).not.toBeInTheDocument();
    expect(row().getByRole("button", { name: rollback })).toHaveTextContent(original.version);
    expect(promoted.pendingRestart).toBe(harness === "codex");
    if (promoted.pendingRestart) {
      const apply = row().getByRole("button", { name: `Apply ${name} update` });
      expect(apply).toBeDisabled();
      const calls = engine.harnessCalls.length;
      await userEvent.click(apply);
      expect(engine.harnessCalls).toHaveLength(calls);
      stillRunning();
    }
    await press(rollback, "rollback_harness");
    const restored = await advance();
    expect(restored.install).toMatchObject({ state: "ready", version: original.version });
    expect(restored.pendingRestart).toBe(false);

    const invoke = vi.spyOn(engine, "invoke");
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(invoke).toHaveBeenCalledWith("interrupt", { thread });
    await act(async () => void engine.play());
    expect(view().turns.at(-1)).toMatchObject({ id: held.turn, state: { state: "interrupted" } });
    expect(screen.queryByRole("button", { name: "Stop" })).not.toBeInTheDocument();
  });

  it("lists every thread under its original project on the same harness after restart", async () => {
    const first = new ReplayTransport(engineData(`${harness}_lifecycle`));
    const session = await mount(first.client);
    const before = first.data.after;
    const invoke = vi.spyOn(first, "invoke");
    if (harness === "codex") {
      await act(async () => void first.play((e) => e.type === "harness" && e.state.install.state === "ready"));
      await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
      expect(invoke).toHaveBeenCalledWith("sign_in", { harness });
    }
    await act(async () => void first.play((e) => e.type === "harness" && e.state.install.state === "ready"
      && (harness !== "codex" || e.state.account.state === "signedIn")));
    const [project] = before.projects;
    const pick = vi.spyOn(session.store.host, "pickFolder").mockResolvedValueOnce(project.path);
    invoke.mockResolvedValueOnce(project);
    await userEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    pick.mockRestore();
    expect(invoke).toHaveBeenCalledWith("add_project", { path: project.path });
    await act(async () => void first.play());
    expect(before.threads.length).toBeGreaterThan(0);

    function checkPlacement(snapshot: Snapshot) {
      expect(snapshot.threads).toHaveLength(before.threads.length);
      for (const { id, title, project } of before.threads) {
        expect(snapshot.threads.find((t) => t.id === id)).toMatchObject({ project, harness, title });
        const folder = before.projects.find((p) => p.id === project)!;
        const section = screen.getByTitle(folder.path).closest("section")!;
        expect(within(section).getByText(title!)).toBeVisible();
      }
    }
    checkPlacement(session.store.get().model!.snapshot);
    session.unmount();
    session.store.dispose();

    const fresh = new ReplayTransport(engineData(`${harness}_restart`));
    const restarted = await mount(fresh.client);
    checkPlacement(restarted.store.get().model!.snapshot);
  });
});
