import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Account, Harness, HarnessState, Snapshot } from "../engine/types";
import { harnessStates } from "../fake/harnesses";
import { bridge } from "../fake/fixtures";
import { applyEvent } from "../state/reduce";
import { fakeEngine, mount, settle } from "../testing/render";

beforeEach(() => localStorage.clear());

/** A fake engine whose snapshot has these harnesses, Codex's with the account given (signed out unless named). */
function engineWith(given: HarnessState[], options: { project?: boolean; account?: Account } = {}) {
  const engine = fakeEngine({ bare: true });
  if (options.project) engine.seedProject(bridge);
  const account = options.account ?? { state: "signedOut" };
  const harnesses = given.map((h) => (h.harness === "codex" ? { ...h, account } : h));
  // The fake's own harnesses too, so what its update check publishes matches.
  (engine as unknown as { snap: { harnesses: HarnessState[] } }).snap.harnesses = harnesses;
  const snapshot = engine.snapshot.bind(engine);
  engine.snapshot = async () => ({ ...(await snapshot()), harnesses });
  return engine;
}

const harnessList = () => within(screen.getByRole("list", { name: "Harnesses" }));

describe("first use", () => {
  it("cancels a Codex sign-in under way and offers it again", async () => {
    const { store } = await mount(engineWith(harnessStates(["codex"]), { account: { state: "signingIn", url: "https://auth.example.invalid/sign-in" } }));
    const open = vi.spyOn(store.host, "openUrl");
    await userEvent.click(screen.getByRole("button", { name: "Open sign-in page" }));
    expect(open).toHaveBeenCalledWith("https://auth.example.invalid/sign-in");
    open.mockRestore();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await settle();
    expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
  });

  it("shows each harness's state and nothing to press when none is installed or managed", async () => {
    const unmanaged = { managed: false };
    await mount(engineWith(harnessStates([], { codex: unmanaged, antigravity: unmanaged, claudeCode: unmanaged })));
    expect(harnessList().getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "CodexNot installed",
      "AntigravityNot installed",
      "Claude CodeNot installed",
    ]);
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("offers Install only for a managed harness that is not installed", async () => {
    await mount(engineWith(harnessStates([], { antigravity: { managed: false } })));
    expect(screen.getAllByRole("button").map((b) => b.getAttribute("aria-label"))).toEqual(["Install Codex", "Install Claude Code"]);
  });

  it("enables Sign in as soon as Codex is installed, before it has started", async () => {
    await mount(engineWith(harnessStates(["codex"])));
    expect(harnessList().getByText("0.174.0")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Choose folder" })).not.toBeInTheDocument();
  });

  it("adds a project folder without a ChatGPT sign-in when only a native harness is ready", async () => {
    const { store } = await mount(engineWith(harnessStates(["claudeCode"])));
    expect(screen.queryByRole("button", { name: "Sign in" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await settle();
    expect(store.get().project).not.toBeNull();
    expect(screen.getByRole("heading", { name: "estimating-demo" })).toBeInTheDocument();
    expect(screen.queryByTitle("Harness")).not.toBeInTheDocument();
  });

  it("offers every ready harness, and the sign-in, when all three are installed", async () => {
    await mount(engineWith(harnessStates(["codex", "antigravity", "claudeCode"])));
    expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
    await userEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await settle();
    await userEvent.click(screen.getByTitle("Harness"));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Codex", "Antigravity", "Claude Code"]);
  });

  it("says why Codex cannot be used when it is too old", async () => {
    const old: HarnessState["install"] = { state: "incompatible", version: "0.173.0", minimum: "0.174.0", path: "/codex", updateAvailable: null, rollbackVersion: null };
    await mount(engineWith(harnessStates([], { codex: { install: old } })));
    expect(harnessList().getByText("0.173.0, needs 0.174.0 or later")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Sign in" })).not.toBeInTheDocument();
  });
});

describe("a returning person", () => {
  it("signs out of Codex from the account menu", async () => {
    const engine = engineWith(harnessStates(["codex"]), { project: true, account: { state: "signedIn", email: "person@example.com", plan: null } });
    const { store } = await mount(engine);
    await userEvent.click(screen.getByRole("button", { name: /person@example\.com/ }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Sign out" }));
    await settle();
    expect(store.get().model!.snapshot.harnesses[0].account.state).toBe("signedOut");
  });

  it("keeps appearance settings but withholds sign-out when it is undeclared", async () => {
    const states = harnessStates(["codex"]);
    const caps = states[0].capabilities;
    states[0].capabilities = { ...caps, actions: caps.actions.filter((action) => action !== "signOut") };
    const account = { state: "signedIn" as const, email: "person@example.com", plan: null };
    await mount(engineWith(states, { project: true, account }));
    await userEvent.click(screen.getByRole("button", { name: /person@example\.com/ }));
    expect(screen.getByRole("group", { name: "Appearance" })).toBeVisible();
    expect(screen.queryByRole("menuitem", { name: "Sign out" })).toBeNull();
  });

  it("opens straight into the workspace while Codex starts", async () => {
    const starting = harnessStates(["codex"], { codex: { runtime: { state: "starting" } } });
    await mount(engineWith(starting, { project: true, account: { state: "unknown" } }));
    expect(screen.queryByRole("list", { name: "Harnesses" })).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "harbour-bridge" })).toBeInTheDocument();
  });

  it("keeps a thread on its own harness when that harness is no longer installed", async () => {
    const engine = engineWith(harnessStates(["codex"]), { project: true, account: { state: "signedIn", email: null, plan: null } });
    const snapshot = engine.snapshot.bind(engine);
    const native = { id: "claudeCode:1", project: bridge.id, title: "Draft", status: { state: "idle" }, unread: false, forkedFrom: null, subagent: null, assignedBy: null, updatedAt: 1, settings: null, harness: "claudeCode" as Harness };
    engine.snapshot = async () => ({ ...(await snapshot()), threads: [native] }) as Snapshot;
    engine.readThread = async () => ({ summary: native, turns: [], seq: 0 }) as never;
    const { store } = await mount(engine);
    await store.selectThread(native.id);
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Claude Code is not installed.");
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
  });
});

it("replaces one harness's state with the engine's event", () => {
  const before = { snapshot: { harnesses: harnessStates(["codex"]), projects: [], threads: [], pending: [], seq: 0 } as Snapshot, views: {} };
  const running: HarnessState = { ...before.snapshot.harnesses[0], runtime: { state: "running" }, runningVersion: "0.174.0" };
  const after = applyEvent(before, { type: "harness", state: running }, 1);
  expect(after.snapshot.harnesses.map((h: HarnessState) => h.runtime.state)).toEqual(["running", "idle", "idle"]);
  expect(after.snapshot.harnesses[0].runningVersion).toBe("0.174.0");
  expect(after.snapshot.seq).toBe(1);
});
