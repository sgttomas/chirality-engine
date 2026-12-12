import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";

import type { Harness, Snapshot } from "../engine/types";
import { harnessStates, readyInstall } from "../fake/harnesses";
import { harnessNames } from "../state/harness";
import { fakeEngine, mount, settle } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";

beforeEach(() => localStorage.clear());

/** The recording's snapshot with Codex installed too, so the picker offers it. */
const withCodex = (s: Snapshot): Snapshot => ({
  ...s,
  harnesses: s.harnesses.map((h) => (h.harness === "codex" ? { ...h, install: readyInstall("codex"), runtime: { state: "idle" } } : h)),
});

async function chooseHarness(harness: Harness) {
  await userEvent.click(screen.getByTitle("Harness"));
  await userEvent.click(screen.getByRole("option", { name: harnessNames[harness] }));
  await settle();
}

async function type(text: string) {
  const box = screen.getByRole("textbox");
  fireEvent.change(box, { target: { value: text, selectionStart: text.length } });
  await settle();
}

describe.each(["antigravity", "claudeCode"] as const)("%s through the shared UI", (harness) => {
  it("selects the harness, picks a workflow, and sends with the native settings", async () => {
    const transport = new ReplayTransport(engineData(harness), withCodex);
    localStorage.setItem("chirality.harness", "codex");
    const { store } = await mount(transport.client);
    if (!store.get().project) await act(async () => void transport.play((e) => e.type === "projects"));
    await chooseHarness(harness);

    const option = transport.data.options!.find((o) => o.id === "model")!;
    const configured = transport.data.configuredOptions!;
    await userEvent.click(screen.getByTitle(option.label));
    const selected = option.choices.find((c) => c.id === configured.find((o) => o.id === option.id)?.current)!;
    await userEvent.click(screen.getByRole("option", { name: selected.label }));
    await settle();
    expect(transport.optionReads.at(-1)).toMatchObject({
      harness,
      thread: null,
      settings: { access: "unknown", values: { [option.id]: selected.id } },
    });
    expect(screen.getByTitle(option.label)).toHaveTextContent(selected.label);
    expect(screen.queryByTitle("Access")).not.toBeInTheDocument();

    const workflow = transport.data.workflows[0];
    await userEvent.click(screen.getByTitle("Workflow"));
    const group = within(screen.getByRole("group", { name: "Workflow" }));
    await userEvent.click(group.getByRole("button", { name: (label) => label.startsWith(workflow.name) }));
    await type("Follow this workflow.");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await settle();
    expect(transport.sent[0]).toMatchObject({
      command: "start_thread",
      args: { harness, message: { text: "Follow this workflow.", workflow: workflow.id }, settings: { access: "unknown", values: Object.fromEntries(configured.map((o) => [o.id, o.current])) } },
    });
    expect(store.get().thread).toBe(transport.data.after.threads[0].id);
    expect(screen.queryByTitle("Harness")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Thread actions" })).not.toBeInTheDocument();

    const pending = await act(async () => transport.play((e) => e.type === "pending"));
    if (pending?.type !== "pending" || pending.request.request.kind !== "choice") throw new Error("Missing native approval");
    const request = pending.request.request;
    const dialog = within(screen.getByRole("dialog", { name: request.title }));
    expect(dialog.getAllByRole("button").map((b) => b.textContent)).toEqual(request.options.map((o) => o.label));
    (document.activeElement as HTMLElement | null)?.blur();
    await userEvent.keyboard("{Enter}");
    expect(transport.answers).toEqual([]);
    const allow = request.options.find((o) => o.id === "allow")!;
    await userEvent.click(dialog.getByRole("button", { name: allow.label }));
    expect(transport.answers[0]).toEqual({ request: pending.request.id, answer: { kind: "choice", id: allow.id } });

    const streamed = await act(async () => transport.play((e) => e.type === "itemDelta" && e.kind === "agentMessage"));
    if (streamed?.type !== "itemDelta") throw new Error("Missing response");
    expect(screen.getByText(streamed.text)).toBeInTheDocument();
    await act(async () => void transport.play((e) => e.type === "turnEnded"));
    await settle();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("continues the original conversation after the default changes", async () => {
    const data = engineData(harness);
    const thread = data.after.threads[0];
    const transport = new ReplayTransport({ ...data, before: data.after, events: [], reads: data.reads.map((r) => ({ ...r, afterEvents: 0 })) }, withCodex);
    localStorage.setItem("chirality.harness", "codex");
    const { store } = await mount(transport.client);
    await act(() => store.selectThread(thread.id));
    await settle();

    expect(screen.queryByTitle("Harness")).not.toBeInTheDocument();
    expect(screen.getByText(harnessNames[harness])).toBeInTheDocument();
    expect(transport.optionReads.at(-1)).toMatchObject({ harness, thread: thread.id });
    const forks = data.after.harnesses.find((h) => h.harness === harness)!.capabilities.actions.includes("fork");
    expect(screen.queryAllByRole("button", { name: "Fork" }).length > 0).toBe(forks);
    await type("Continue.");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(transport.sent[0]).toMatchObject({ command: "send", args: { thread: thread.id, message: { text: "Continue." }, settings: { access: "unknown" } } });
  });
});

it("starts a Codex conversation when an installed harness cannot start", async () => {
  const codex = engineData("text_turn");
  const transport = new ReplayTransport(codex, (s) => ({
    ...s,
    harnesses: harnessStates(["codex", "antigravity"], { codex: { account: { state: "signedIn", email: null, plan: null } } }),
  }));
  transport.refuse.set("harness_options", { kind: "invalid", message: "Executable unavailable" });
  const { store } = await mount(transport.client);
  if (!store.get().project) await act(async () => void transport.play((e) => e.type === "projects"));
  await chooseHarness("antigravity");
  expect(screen.getByRole("alert")).toHaveTextContent("Executable unavailable");
  await chooseHarness("codex");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  await type("Hello");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  await settle();
  expect(transport.sent[0].command).toBe("start_thread");
  expect(store.get().thread).toBe(codex.after.threads[0].id);
  expect(screen.queryByTitle("Harness")).not.toBeInTheDocument();
});

it("adds the first project while Codex is signed out when a native harness is ready", async () => {
  const native = engineData("antigravity");
  const engine = fakeEngine({ bare: true });
  const snapshot = engine.snapshot.bind(engine);
  engine.snapshot = async () => ({ ...await snapshot(), harnesses: harnessStates(["codex", "antigravity"]) });
  const client = Object.assign(engine, { harnessOptions: async () => native.options! });
  const { store } = await mount(client);
  expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
  await userEvent.click(screen.getByRole("button", { name: "Choose folder" }));
  await settle();
  expect(store.get().model!.snapshot.harnesses[0].account.state).toBe("signedOut");
  expect(store.get().project).not.toBeNull();
  expect(screen.getByTitle("Harness")).toHaveTextContent("Antigravity");
});

it("answers the Antigravity question and stops the next turn with a follow-up draft still in the composer", async () => {
  const transport = new ReplayTransport(engineData("antigravity"));
  const { store } = await mount(transport.client);
  const question = await act(async () => transport.play((e) => e.type === "pending" && e.request.request.kind === "form"));
  if (question?.type !== "pending") throw new Error("Missing native form");
  await act(() => store.selectThread(question.request.thread));
  const first = within(screen.getByRole("dialog"));
  await userEvent.click(first.getByRole("radio", { name: "Green" }));
  await userEvent.click(first.getByRole("button", { name: "Answer" }));
  expect(transport.answers[0]).toEqual({ request: question.request.id, answer: { kind: "form", values: { q1: { kind: "one", id: "2" } } } });

  const grouped = await act(async () => transport.play((e) => e.type === "pending" && e.request.request.kind === "form"));
  if (grouped?.type !== "pending") throw new Error("Missing grouped form");
  const form = within(screen.getByRole("dialog"));
  await userEvent.click(form.getByRole("checkbox", { name: "Blue" }));
  await userEvent.click(form.getByRole("checkbox", { name: "Green" }));
  const own = form.getAllByRole("textbox", { name: "Other" });
  await userEvent.type(own[0], "Yellow");
  await userEvent.type(own[1], "Charlie");
  await userEvent.click(form.getByRole("button", { name: "Answer" }));
  expect(transport.answers[1]).toEqual({ request: grouped.request.id, answer: { kind: "form", values: {
    q1: { kind: "many", ids: ["1", "2"] }, q1_other: { kind: "text", value: "Yellow" }, q2_other: { kind: "text", value: "Charlie" },
  } } });
  await act(async () => void transport.play((e) => e.type === "turnStarted"));
  await type("Draft for later");
  expect(screen.queryByRole("button", { name: "Steer" })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(transport.calls).toContain("interrupt");
  await act(async () => void transport.play());
  await settle();
  expect(screen.getByText("Stopped")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Send" })).toBeEnabled();
});

it("offers Claude Code alone when Antigravity’s executable is missing", async () => {
  const transport = new ReplayTransport(engineData("claudeCode"));
  expect(transport.data.before.harnesses.find((h) => h.harness === "antigravity")?.install.state).toBe("failed");
  localStorage.setItem("chirality.harness", "antigravity");
  await mount(transport.client);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(screen.queryByTitle("Harness")).not.toBeInTheDocument();
  expect(transport.optionReads.at(-1)).toMatchObject({ harness: "claudeCode" });
  await type("Hello.");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  expect(transport.sent[0]).toMatchObject({ command: "start_thread", args: { harness: "claudeCode" } });
});

it("answers Claude Code’s question and stops its streaming response", async () => {
  const transport = new ReplayTransport(engineData("claudeCode"));
  const { store } = await mount(transport.client);
  const ask = await act(async () => transport.play((e) => e.type === "pending" && e.request.request.kind === "form"));
  if (ask?.type !== "pending" || ask.request.request.kind !== "form") throw new Error("Missing Claude Code question");
  await act(() => store.selectThread(ask.request.thread));
  const form = within(screen.getByRole("dialog", { name: ask.request.request.title }));
  const field = ask.request.request.fields.find((f) => f.input.kind === "oneOrText")!;
  if (field.input.kind !== "oneOrText") throw new Error("Missing answer choices");
  const picked = field.input.choices.find((c) => c.id === "Blue")!;
  const submit = form.getByRole("button", { name: "Answer" });
  expect(submit).toBeDisabled();
  const own = form.getByRole("textbox", { name: "Your answer" });
  await userEvent.type(own, "Purple");
  expect(submit).toBeEnabled();
  await userEvent.click(form.getByRole("radio", { name: picked.label }));
  expect(own).toHaveValue("");
  await userEvent.click(form.getByRole("button", { name: "Answer" }));
  expect(transport.answers).toEqual([{ request: ask.request.id, answer: { kind: "form", values: { [field.id]: { kind: "one", id: picked.id } } } }]);
  const multi = await act(async () => transport.play((e) => e.type === "pending" && e.request.request.kind === "form"));
  if (multi?.type !== "pending" || multi.request.request.kind !== "form") throw new Error("Missing Claude Code multi-select");
  const question = multi.request.request.fields.find((f) => f.input.kind === "manyOrText")!;
  if (question.input.kind !== "manyOrText") throw new Error("Missing multi-select choices");
  const red = question.input.choices.find((c) => c.id === "Red")!;
  const group = within(screen.getByRole("dialog", { name: multi.request.request.title }));
  const give = group.getByRole("button", { name: "Answer" });
  expect(give).toBeDisabled();
  const custom = group.getByRole("textbox", { name: "Your answer" });
  await userEvent.type(custom, "  ");
  expect(give).toBeDisabled();
  await userEvent.clear(custom);
  await userEvent.type(custom, "Teal");
  expect(give).toBeEnabled();
  const checkbox = group.getByRole("checkbox", { name: red.label });
  await userEvent.click(checkbox);
  expect(custom).toHaveValue("Teal");
  await userEvent.click(give);
  expect(transport.answers[1]).toEqual({ request: multi.request.id, answer: { kind: "form", values: {
    [question.id]: { kind: "manyWithText", ids: [red.id], text: "Teal" },
  } } });

  await act(async () => void transport.play((e) => e.type === "itemDelta" && e.text.includes("Waiting for Stop")));
  expect(screen.getByText(/Waiting for Stop/)).toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(transport.calls).toContain("interrupt");
  await act(async () => void transport.play());
  await settle();
  expect(screen.getByText("Stopped")).toBeInTheDocument();
});

it("routes by harness when both catalogs offer the same Claude model", async () => {
  const agy = engineData("antigravity");
  const claude = engineData("claudeCode");
  const model = claude.configuredOptions!.find((o) => o.id === "model")!;
  const choice = model.choices.find((c) => c.id === model.current)!;
  // Exercise an overlapping catalog using the model returned by the Claude Code recording.
  const shared = { ...model, choices: [choice] };
  const transport = new ReplayTransport({
    ...agy, options: [shared], configuredOptions: [shared],
    before: { ...agy.before, harnesses: harnessStates(["antigravity", "claudeCode"]) },
  });
  localStorage.setItem("chirality.harness", "claudeCode");
  await mount(transport.client);
  await chooseHarness("antigravity");
  await userEvent.click(screen.getByTitle(model.label));
  await userEvent.click(screen.getByRole("option", { name: choice.label }));
  await settle();
  await type("Use this model.");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  expect(transport.sent[0].args).toMatchObject({ harness: "antigravity", settings: { access: "unknown", values: { model: choice.id } } });
});

it("keeps the Codex default while it starts and its account is loading", async () => {
  const data = engineData("antigravity");
  const transport = new ReplayTransport(data, (snapshot) => ({
    ...snapshot, harnesses: harnessStates(["codex", "antigravity"], { codex: { runtime: { state: "starting" }, account: { state: "unknown" } } }),
  }));
  transport.refuse.set("harness_options", { kind: "invalid", message: "Executable unavailable" });
  await mount(transport.client);
  expect(screen.getByTitle("Harness")).toHaveTextContent("Codex");
  expect(transport.optionReads).toHaveLength(0);
  expect(screen.queryByText("Executable unavailable")).not.toBeInTheDocument();
});

it("restores the view when Retry opens a previously unavailable session", async () => {
  const data = engineData("antigravity");
  const thread = data.after.threads[0].id;
  const transport = new ReplayTransport({ ...data, before: data.after, events: [], reads: data.reads.map(r => ({ ...r, afterEvents: 0 })) });
  const { store } = await mount(transport.client);
  const error = { kind: "invalid", message: "Sign in first" } as const;
  transport.refuse.set("read_thread", error);
  transport.refuse.set("harness_options", error);
  await act(() => store.selectThread(thread));
  await settle();
  expect(store.get().model?.views[thread]).toBeUndefined();
  transport.refuse.clear();
  await userEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle();
  expect(store.get().model?.views[thread]?.turns.length).toBeGreaterThan(0);
});

it("keeps Retry for a native start that failed, and recovers with it", async () => {
  const data = engineData("antigravity");
  const states = harnessStates(["antigravity"]);
  const transport = new ReplayTransport({ ...data, before: { ...data.before, harnesses: states } });
  const message = "Sign in with agy acp --login in a terminal, then try again.";
  transport.refuse.set("harness_options", { kind: "invalid", message });
  const { store } = await mount(transport.client);
  if (!store.get().project) await act(async () => void transport.play((e) => e.type === "projects"));
  await settle();
  const failed = { ...states[1], runtime: { state: "failed", message } } as const;
  await act(async () => transport.emit({ type: "harness", state: failed }));
  await settle();
  expect(store.get().model!.snapshot.harnesses[1].runtime).toEqual(failed.runtime);
  expect(screen.getByText(message)).toBeInTheDocument();
  transport.refuse.clear();
  await userEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle();
  const option = data.options!.find((o) => o.id === "model")!;
  expect(screen.getByTitle(option.label)).toBeInTheDocument();
  expect(screen.queryByText(message)).not.toBeInTheDocument();
});

it("asks no settings of a harness that is not installed, and says why", async () => {
  const data = engineData("antigravity");
  const states = harnessStates(["codex"], { antigravity: { install: { state: "failed", message: "Antigravity at /missing cannot be used." } } });
  const transport = new ReplayTransport({ ...data, before: { ...data.before, harnesses: states } });
  const thread = data.after.threads[0].id;
  const { store } = await mount(transport.client);
  await act(async () => void transport.play());
  await act(() => store.selectThread(thread));
  await settle();
  expect(screen.getByRole("alert")).toHaveTextContent("Antigravity at /missing cannot be used.");
  expect(transport.optionReads).toHaveLength(0);
  expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
});
