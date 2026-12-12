import { expect, it } from "vitest";

import { createEngineClient } from "./client";
import { engineCommands, engineEvent } from "./commands";

it("dispatches each client method once under its declared name and subscribes only to events", async () => {
  const invoked: string[] = [];
  const listened: string[] = [];
  const client = createEngineClient({
    async invoke(command) {
      invoked.push(command);
      return undefined as never;
    },
    async listen(event) {
      listened.push(event);
      return () => {};
    },
  });
  const names = new Set<string>();
  for (const [method, call] of Object.entries(client)) {
    if (method === "subscribe") continue;
    const expected = method.replace(/[A-Z]/g, (letter) => "_" + letter.toLowerCase());
    names.add(expected);
    await call();
    expect(invoked.splice(0)).toEqual([expected]);
  }
  await client.subscribe(() => {});
  expect(invoked).toEqual([]);
  expect(listened).toEqual([engineEvent]);
  expect([...names]).toEqual(engineCommands);
});
