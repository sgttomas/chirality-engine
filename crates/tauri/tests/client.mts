// The headless webview's transport. Rust supplies the same IPC response a
// webview receives, one line per invocation. Run directly with Node 24.
import { registerHooks } from "node:module";
import { createInterface } from "node:readline";
import { strict as assert } from "node:assert";
import type { Transport } from "../../../packages/ui/src/engine/client";

registerHooks({
  resolve(specifier, context, next) {
    return next(/^\.\/[\w-]+$/.test(specifier) ? specifier + ".ts" : specifier, context);
  },
});
const { createEngineClient } = await import("../../../packages/ui/src/engine/client.ts");
const { enginePrefix } = await import("../../../packages/ui/src/engine/commands.ts");
const replies = createInterface({ input: process.stdin });
const lines = replies[Symbol.asyncIterator]();
const transport: Transport = {
  async invoke(command, args) {
    console.log(JSON.stringify({ command: enginePrefix + command, args }));
    const reply = await lines.next();
    assert(!reply.done, "the IPC adapter closed before answering");
    return JSON.parse(reply.value);
  },
  async listen() { throw new Error("events go to the store"); },
};

try {
  const client = createEngineClient(transport);
  const thread = await client.startThread(
    process.argv[2], "codex",
    { text: "STUB[check] check the estimate", attachments: [], workflow: null, threads: [] },
    { access: "ask", values: { model: "gpt-6.2-sol", effort: "low" } },
  );
  assert.equal(typeof thread, "string");
  assert(thread.length > 0);
} finally {
  replies.close();
}
