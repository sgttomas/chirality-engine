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

  const start = (text: string) => client.tryStartTurn(
    project.id, thread, { text, attachments: [], workflow: null, threads: [] },
    { access: "ask", values: { model: "gpt-6.2-sol", effort: "low" } },
  );
  // The driver routes the first invocation through the window with no grant.
  await start("Denied by the application").then(
    () => { throw new Error("the ungranted window entered Engine"); },
    (error) => { if (!String(error).includes("not allowed")) throw error; },
  );
  await start("Settings lost in transit").then(
    () => { throw new Error("an incomplete request was admitted"); },
    (error) => { if (!String(error).includes("settings")) throw error; },
  );
  const admission = await start("STUB[none] check the estimate");
  if (admission.kind !== "accepted" || admission.turn === view.turns[0].id) throw new Error("missing fresh turn");
  if ((await start("Hold this request here")).kind !== "notIdle") throw new Error("missing busy refusal");
  const second = await client.readThread(thread);
  if (second.turns.length !== 2 || second.turns[1].id !== admission.turn) throw new Error("wrong admitted turn");
}
