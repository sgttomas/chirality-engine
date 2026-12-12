import type { EngineClient } from "./client";

export async function turn(client: EngineClient, path: string) {
  const before = await client.snapshot();
  const project = await client.addProject(path);
  const thread = await client.startThread(
    project.id, "codex",
    { text: "STUB[check] check the estimate", attachments: [], workflow: null, threads: [] },
    { access: "ask", values: { model: "gpt-6.2-sol", effort: "low" } },
  );
  const view = await client.readThread(thread);
  const after = await client.snapshot();
  if (view.summary.id !== thread || after.seq <= before.seq) throw new Error("missing thread or events");
}
