// A web page a harness asks the person to open, as the engine shows Codex's request.
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import made from "../../../../crates/adapters/src/codex/elicit_requests.json";
import type { Request } from "../engine/types";
import { fakeEngine, mount, settle, testHost } from "../testing/render";
import { Approval } from "./composer/Approval";

const asked = made.url as Extract<Request, { kind: "url" }>;

async function show(request: Request) {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  const openUrl = vi.spyOn(testHost, "openUrl");
  await mount(engine, <Approval pending={{ id: "req-1", thread: "thread-1", request }} />);
  return { answer, openUrl };
}

afterEach(() => vi.restoreAllMocks());

it("opens the page and tells the harness it was opened", async () => {
  const { answer, openUrl } = await show(asked);
  const ask = screen.getByRole("dialog", { name: "Sign in to the service" });
  expect(ask).toHaveTextContent("https://example.com/auth");
  await userEvent.click(screen.getByRole("button", { name: "Open" }));
  await settle();
  expect(openUrl).toHaveBeenCalledWith("https://example.com/auth");
  expect(answer).toHaveBeenCalledWith("req-1", { kind: "allow" });
});

it("declines without opening the page, or declines and stops", async () => {
  const { answer, openUrl } = await show(asked);
  await userEvent.click(screen.getByRole("button", { name: "Decline" }));
  await settle();
  await userEvent.click(screen.getByRole("button", { name: "Decline and stop" }));
  await settle();
  expect(answer.mock.calls).toEqual([["req-1", { kind: "decline" }], ["req-1", { kind: "cancel" }]]);
  expect(openUrl).not.toHaveBeenCalled();
});

it("offers no Open for an address that is not a web page", async () => {
  const { openUrl } = await show({ ...asked, url: "file:///etc/hosts" });
  expect(screen.getByRole("dialog", { name: "Sign in to the service" })).toHaveTextContent("file:///etc/hosts");
  expect(screen.queryByRole("button", { name: "Open" })).not.toBeInTheDocument();
  await userEvent.keyboard("{Enter}");
  await settle();
  expect(openUrl).not.toHaveBeenCalled();
});
