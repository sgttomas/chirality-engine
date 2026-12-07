import { fireEvent, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import type { Request } from "../engine/types";
import { fakeEngine, mount, settle } from "../testing/render";
import { NativeForm } from "./composer/NativeForm";

const request: Extract<Request, { kind: "form" }> = {
  kind: "form",
  title: "Settings",
  fields: [
    { id: "count", label: "Count", required: true, input: { kind: "number", integer: true } },
    { id: "ratio", label: "Ratio", required: false, input: { kind: "number", integer: false } },
    { id: "ok", label: "Proceed", required: true, input: { kind: "boolean" } },
    { id: "notify", label: "Notify", required: false, input: { kind: "boolean" } },
  ],
};

it("answers a harness's yes-or-no and number fields as typed values", async () => {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  await mount(engine, <NativeForm id="req-1" request={request} />);
  const submit = screen.getByRole("button", { name: "Answer" });
  expect(submit).toBeDisabled();
  fireEvent.change(screen.getByRole("textbox", { name: "Count" }), { target: { value: "2.5" } });
  await settle();
  expect(submit).toBeDisabled();
  fireEvent.change(screen.getByRole("textbox", { name: "Count" }), { target: { value: "3" } });
  fireEvent.change(screen.getByRole("textbox", { name: "Ratio" }), { target: { value: "0.25" } });
  await userEvent.click(screen.getByRole("checkbox", { name: "Proceed" }));
  await settle();
  await userEvent.click(submit);
  await settle();
  expect(answer).toHaveBeenCalledWith("req-1", {
    kind: "form",
    values: { count: { kind: "number", value: "3" }, ratio: { kind: "number", value: "0.25" }, ok: { kind: "boolean", value: true } },
  });
});

it("sends an unticked required yes-or-no as no, and leaves an empty optional number out", async () => {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  await mount(engine, <NativeForm id="req-2" request={request} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Count" }), { target: { value: "-7" } });
  fireEvent.change(screen.getByRole("textbox", { name: "Ratio" }), { target: { value: "a quarter" } });
  await settle();
  expect(screen.getByRole("button", { name: "Answer" })).toBeDisabled();
  fireEvent.change(screen.getByRole("textbox", { name: "Ratio" }), { target: { value: " " } });
  await settle();
  await userEvent.click(screen.getByRole("button", { name: "Answer" }));
  await settle();
  expect(screen.getByRole("checkbox", { name: "Notify (optional)" })).not.toBeChecked();
  expect(answer).toHaveBeenCalledWith("req-2", { kind: "form", values: { count: { kind: "number", value: "-7" }, ok: { kind: "boolean", value: false } } });
});
