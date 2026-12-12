import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { harnessNames, harnessState } from "../state/harness";
import { mount, settle } from "../testing/render";
import { engineData, ReplayTransport } from "../testing/replay";
import { Harnesses } from "./Harnesses";

beforeEach(() => localStorage.clear());

describe.each(["claudeCode", "antigravity"] as const)("%s supplier sign-in", (harness) => {
  const name = harnessNames[harness];
  const signIn = `Sign in to ${name}`;
  const again = `Sign in again to ${name}`;
  const cancel = `Cancel ${name} sign-in`;
  const row = () => within(within(screen.getByRole("list", { name: "Harnesses" })).getByText(name).closest("li")!);
  const press = (action: string) => userEvent.click(row().getByRole("button", { name: action }));

  it("offers sign-in after installation, leaves the browser to the supplier and lets the person cancel or retry", async () => {
    const transport = new ReplayTransport(engineData(`${harness}_lifecycle`));
    const invoke = vi.spyOn(transport, "invoke");
    const { store } = await mount(transport.client);
    const open = vi.spyOn(store.host, "openUrl");
    expect(row().queryByRole("button", { name: signIn })).toBeNull();
    await act(async () => void transport.play((e) => e.type === "harness" && e.state.install.state === "ready"));
    expect(transport.calls).not.toContain("sign_in");
    await press(signIn);
    expect(invoke).toHaveBeenCalledWith("sign_in", { harness });
    await act(async () => void transport.play((e) => e.type === "harness" && e.state.account.state === "browserSignIn"));
    expect(row().getByRole("status")).toHaveTextContent(/browser/);
    expect(row().queryByRole("button", { name: signIn })).toBeNull();
    await press(cancel);
    expect(invoke).toHaveBeenCalledWith("cancel_sign_in", { harness });
    const pending = harnessState(store.get().model!.snapshot, harness)!;
    act(() => transport.emit({ type: "harness", state: { ...pending, account: { state: "unknown" } } }));
    transport.refuse.set("sign_in", { kind: "invalid", message: `${name} sign-in failed. Try again.` });
    await press(signIn);
    expect(screen.getByRole("alert")).toHaveTextContent(`${name} sign-in failed`);
    transport.refuse.clear();
    await press(signIn);
    act(() => transport.emit({ type: "harness", state: pending }));
    await act(async () => void transport.play((e) => e.type === "harness" && e.state.account.state === "signedIn"));
    expect(row().getByText("Signed in")).toBeVisible();
    expect(row().getByRole("button", { name: again })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Choose folder" })).toBeEnabled();
    expect(open).not.toHaveBeenCalled();
    open.mockRestore();
  });

  it("renews from the workspace after restart, refreshes failed settings and keeps the draft unsent", async () => {
    const transport = new ReplayTransport({ ...engineData(`${harness}_restart`), options: engineData(harness).options });
    transport.refuse.set("harness_options", { kind: "invalid", message: "Authentication required" });
    const invoke = vi.spyOn(transport, "invoke");
    await mount(transport.client);
    expect(screen.getByRole("alert")).toHaveTextContent("Authentication required");
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "Keep this" } });
    await userEvent.click(screen.getByRole("button", { name: /^Harnesses/ }));
    await press(signIn);
    expect(invoke).toHaveBeenCalledWith("sign_in", { harness });
    await act(async () => void transport.play((e) => e.type === "harness" && e.state.account.state === "browserSignIn"));
    expect(row().getByRole("button", { name: cancel })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(transport.optionReads).toHaveLength(0);
    transport.refuse.clear();
    await act(async () => void transport.play((e) => e.type === "harness" && e.state.account.state === "signedIn"));
    await settle();
    expect(transport.optionReads).toHaveLength(1);
    expect(transport.optionReads[0]).toMatchObject({ harness, thread: null });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("button", { name: "Send" })).toBeEnabled();
    expect(box).toHaveValue("Keep this");
    expect(transport.sent).toEqual([]);
    await press(again);
    expect(transport.calls.filter((call) => call === "sign_in")).toHaveLength(2);
  });

  it("withholds the action when the adapter withdraws its declaration", async () => {
    const transport = new ReplayTransport(engineData(`${harness}_restart`));
    const { store } = await mount(transport.client);
    await userEvent.click(screen.getByRole("button", { name: /^Harnesses/ }));
    const state = harnessState(store.get().model!.snapshot, harness)!;
    const caps = state.capabilities;
    act(() => transport.emit({ type: "harness", state: { ...state, capabilities: { ...caps, actions: caps.actions.filter((a) => a !== "signIn") } } }));
    expect(row().queryByRole("button", { name: signIn })).toBeNull();
  });
});

it.each(["codex", "claudeCode", "antigravity"] as const)("keeps both cancellation actions when %s sign-in overlaps an update", async (harness) => {
  const name = harnessNames[harness];
  const transport = new ReplayTransport(engineData(`${harness}_restart`));
  const invoke = vi.spyOn(transport, "invoke");
  await mount(transport.client, <Harnesses />);
  const signing = transport.data.events.find((e) => e.type === "harness" && e.state.account.state === "browserSignIn");
  const updating = await act(async () => transport.play((e) => e.type === "harness" && e.state.operation?.state === "updating" && e.state.operation.bytes > 0));
  if (updating?.type !== "harness") throw new Error("Missing managed download");
  const account = harness === "codex"
    ? { state: "signingIn" as const, url: "https://auth.example.invalid/sign-in" }
    : signing?.type === "harness" && signing.state.account;
  if (!account) throw new Error("Missing supplier sign-in");
  act(() => transport.emit({ type: "harness", state: { ...updating.state, account } }));
  const row = within(screen.getByText(name).closest("li")!);
  expect(row.getByText(/Updating to/)).toHaveTextContent("50%");
  await userEvent.click(row.getByRole("button", { name: `Cancel ${name}` }));
  expect(invoke).toHaveBeenCalledWith("cancel_harness_install", { harness });
  await userEvent.click(row.getByRole("button", { name: harness === "codex" ? "Cancel" : `Cancel ${name} sign-in` }));
  expect(invoke).toHaveBeenCalledWith("cancel_sign_in", { harness });
});
