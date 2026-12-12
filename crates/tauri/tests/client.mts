// Node 24 runs the webview's typed calls against headless Tauri. Only the
// two-command application substitutes its own generated commands module.
import { registerHooks } from "node:module";
import { createInterface } from "node:readline";
import { strict as assert } from "node:assert";
import type { Transport } from "../../../packages/ui/src/engine/client";

const [, , path, mode] = process.argv;
const trial = mode !== "turn";
registerHooks({
  resolve(specifier, context, next) {
    if (trial && specifier === "./commands") return next(new URL("./ipc/commands.ts", import.meta.url).href, context);
    return next(/^\.\/[\w-]+$/.test(specifier) ? specifier + ".ts" : specifier, context);
  },
});
const { createEngineClient } = await import("../../../packages/ui/src/engine/client.ts");
const { enginePrefix } = await import(trial ? "./ipc/commands.ts" : "../../../packages/ui/src/engine/commands.ts");
const replies = createInterface({ input: process.stdin });
const lines = replies[Symbol.asyncIterator]();
const transport: Transport = {
  async invoke(command, args) {
    console.log(JSON.stringify({ command: enginePrefix + command, args }));
    const reply = await lines.next();
    assert(!reply.done, "the IPC adapter closed before answering");
    const result = JSON.parse(reply.value);
    if ("Err" in result) throw result.Err;
    return result.Ok;
  },
  async listen() { throw new Error("events go to the store"); },
};

try {
  const client = createEngineClient(transport);
  if (!trial) {
    const { turn } = await import("./turn.ts");
    await turn(client, path);
  } else {
    const { probe } = await import("./ipc/probe.ts");
    if (mode === "denied") await assert.rejects(probe(client, path), /not allowed/);
    else {
      const project = await probe(client, path);
      assert.equal(project.path, path);
      assert(project.id.length > 0);
    }
  }
} finally {
  replies.close();
}
