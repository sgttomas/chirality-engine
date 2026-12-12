import { expect, it } from "vitest";

import { meetsMinimum } from "./harness";

it.each([
  ["1.2.3", "1.2.3", true],
  ["1.2.10", "1.2.9", true],
  ["1.9.10", "1.10.0", false],
  ["10.0.0", "9.99.99", true],
  ["0.9.0", "1.0.0", false],
  ["1.2.9007199254740992", "1.2.9007199254740993", false],
  ["18446744073709551615.0.0", "1.0.0", true],
] as const)("compares release %s with minimum %s", (release, minimum, eligible) => {
  expect(meetsMinimum(release, minimum)).toBe(eligible);
});

it.each(["", "1.2", "1.2.3.4", "01.2.3", "1..3", "1.2.-3", "v1.2.3", "1.2.3-beta", "1.2.3 ", "1.2.18446744073709551616"])(
  "does not allow a rollback with invalid version %j",
  (invalid) => {
    expect(meetsMinimum(invalid, "0.0.0")).toBe(false);
    expect(meetsMinimum("9.9.9", invalid)).toBe(false);
  },
);
