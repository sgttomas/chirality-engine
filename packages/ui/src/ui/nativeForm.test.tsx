import { fireEvent, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import type { Request } from "../engine/types";
import { fakeEngine, mount, settle } from "../testing/render";
import made from "../../../../crates/adapters/src/codex/elicit_requests.json";
import { NativeForm } from "./composer/NativeForm";

const request: Extract<Request, { kind: "form" }> = {
  kind: "form",
  title: "Settings",
  fields: [
    { id: "count", label: "Count", required: true, input: { kind: "number", integer: true, min: null, max: null }, default: null },
    { id: "ratio", label: "Ratio", required: false, input: { kind: "number", integer: false, min: null, max: null }, default: null },
    { id: "ok", label: "Proceed", required: true, input: { kind: "boolean" }, default: null },
    { id: "notify", label: "Notify", required: false, input: { kind: "boolean" }, default: null },
  ],
};

it("answers a harness's yes-or-no and number fields as typed values", async () => {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  await mount(engine, <NativeForm id="req-1" request={request} />);
  const submit = screen.getByRole("button", { name: "Answer" });
  expect(submit).toBeDisabled();
  fireEvent.change(screen.getByRole("spinbutton", { name: "Count" }), { target: { value: "2.5" } });
  await settle();
  expect(submit).toBeDisabled();
  fireEvent.change(screen.getByRole("spinbutton", { name: "Count" }), { target: { value: "3" } });
  fireEvent.change(screen.getByRole("spinbutton", { name: "Ratio" }), { target: { value: "0.25" } });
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
  fireEvent.change(screen.getByRole("spinbutton", { name: "Count" }), { target: { value: "-7" } });
  fireEvent.change(screen.getByRole("spinbutton", { name: "Ratio" }), { target: { value: "a quarter" } });
  await settle();
  expect(screen.getByRole("spinbutton", { name: "Ratio" })).toHaveValue(null);
  await userEvent.click(screen.getByRole("button", { name: "Answer" }));
  await settle();
  expect(screen.getByRole("checkbox", { name: "Notify (optional)" })).not.toBeChecked();
  expect(answer).toHaveBeenCalledWith("req-2", { kind: "form", values: { count: { kind: "number", value: "-7" }, ok: { kind: "boolean", value: false } } });
});

const settings = made.form as Extract<Request, { kind: "form" }>;

it("proposes the harness's defaults and sends them unless changed", async () => {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  await mount(engine, <NativeForm id="req-3" request={settings} />);
  expect(screen.getByRole("textbox", { name: "Name" })).toHaveValue("Ann");
  expect(screen.getByRole("checkbox", { name: "Notify (optional)" })).toBeChecked();
  expect(screen.getByRole("spinbutton", { name: "Ratio" })).toHaveValue(0.25);
  fireEvent.change(screen.getByRole("spinbutton", { name: "Count" }), { target: { value: "2" } });
  await settle();
  await userEvent.click(screen.getByRole("button", { name: "Answer" }));
  await settle();
  expect(answer).toHaveBeenCalledWith("req-3", {
    kind: "form",
    values: {
      name: { kind: "text", value: "Ann" },
      notify: { kind: "boolean", value: true },
      ratio: { kind: "number", value: "0.25" },
      count: { kind: "number", value: "2" },
    },
  });
});

it("takes a number only within the harness's bounds", async () => {
  const engine = fakeEngine();
  const answer = vi.spyOn(engine, "answer").mockResolvedValue(undefined);
  await mount(engine, <NativeForm id="req-4" request={settings} />);
  const count = screen.getByRole("spinbutton", { name: "Count" });
  expect([count.getAttribute("min"), count.getAttribute("max"), count.getAttribute("step")]).toEqual(["1", "5", "1"]);
  expect(screen.getByRole("spinbutton", { name: "Ratio" })).toHaveAttribute("step", "any");
  const submit = screen.getByRole("button", { name: "Answer" });
  for (const outside of ["6", "0"]) {
    fireEvent.change(count, { target: { value: outside } });
    await settle();
    expect(submit).toBeDisabled();
  }
  fireEvent.change(count, { target: { value: "5" } });
  await settle();
  await userEvent.click(submit);
  await settle();
  expect(answer).toHaveBeenCalledWith("req-4", expect.objectContaining({ values: expect.objectContaining({ count: { kind: "number", value: "5" } }) }));
});
