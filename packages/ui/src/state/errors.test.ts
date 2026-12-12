import { act, screen } from "@testing-library/react";
import { expect, it } from "vitest";

import { describeError, type EngineError } from "./index";
import { fakeEngine, mount } from "../testing/render";

it.each([
  ["codex", "Codex"],
  ["claudeCode", "Claude Code"],
  ["antigravity", "Antigravity"],
] as const)("identifies an unavailable %s once and keeps the reason", async (harness, name) => {
  const { store } = await mount(fakeEngine());
  const error: EngineError = { kind: "unavailable", harness, message: "the process stopped" };
  await act(() => store.attempt(() => Promise.reject(error)));
  const notice = screen.getByRole("alert");
  expect(notice).toHaveTextContent(name);
  expect(notice).toHaveTextContent(error.message);
  const message = `${name} is not installed`;
  expect(describeError({ ...error, message })).toBe(message);
  expect(describeError({ ...error, kind: "supplier" })).toBe(error.message);
});

it("keeps the original reason when the harness is unknown", () => {
  expect(describeError({ kind: "unavailable", harness: "other", message: "offline" })).toBe("offline");
  expect(describeError({ kind: "unavailable", message: "offline" })).toBe("offline");
  expect(describeError(new Error("disconnected"))).toBe("disconnected");
});
