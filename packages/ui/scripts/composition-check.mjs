// Build from the installed tarball, including an entry that never imports the styled parts.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { JSDOM } from "jsdom";

export function writeComposition(write) {
  write("src/state.ts", `export { Store, EngineProvider, ConversationScope, useStore, createEngineClient } from "@chirality/engine-ui/state";\n`);
  write("src/host.css", ".primary { color: rgb(19, 91, 47); }");
  write("src/parts.tsx", `import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { ConversationScope, EngineProvider, Store, useStore, type EngineClient } from "@chirality/engine-ui/state";
import { Composer, EngineRegion, Harnesses, ItemView, Turns } from "@chirality/engine-ui";
import { buildScene, fakeHost } from "@chirality/engine-ui/fake";
import "./host.css";
import "@chirality/engine-ui/tokens.css";

function Pane() {
  const id = useStore((s) => s.thread);
  return <section data-thread={id}>
    <EngineRegion><Turns /><Composer /></EngineRegion>
  </section>;
}

export async function mount(client: EngineClient) {
  const store = new Store(client, fakeHost);
  await store.start();
  const threads = store.get().model!.snapshot.threads;
  const root = createRoot(document.getElementById("root")!);
  flushSync(() => root.render(
    <EngineProvider store={store}>
      <button id="host" className="primary">Host</button>
      <ItemView.Provider value={() => undefined}>
        {threads.map((t) => <ConversationScope key={t.id} project={t.project} thread={t.id}><Pane /></ConversationScope>)}
      </ItemView.Provider>
      <EngineRegion><Harnesses /></EngineRegion>
    </EngineProvider>,
  ));
  return () => { root.unmount(); store.dispose(); };
}

export async function run() {
  return mount((await buildScene("assignment")).engine);
}
`);
  write("parts.config.mjs", `import react from "@vitejs/plugin-react";
export default ({ mode }) => ({
  plugins: [react()],
  define: { "process.env.NODE_ENV": JSON.stringify("production") },
  build: {
    outDir: "dist-" + mode,
    lib: { entry: mode === "state" ? "src/state.ts" : "src/parts.tsx", formats: ["es"], fileName: () => "entry.js" }
  }
});
`);
}

export async function checkComposition(app, run) {
  for (const mode of ["state", "parts"]) {
    run("npx", ["vite", "build", "--config", "parts.config.mjs", "--mode", mode, "--logLevel", "warn"], app);
  }
  if (readdirSync(join(app, "dist-state"), { recursive: true }).some((f) => f.endsWith(".css"))) {
    throw new Error("The state entry brought CSS into the host");
  }
  const dir = join(app, "dist-parts");
  const dom = new JSDOM('<div id="root"></div>', { url: "https://example.invalid/" });
  const { window } = dom;
  const { document } = window;
  Object.assign(globalThis, { window, document, localStorage: window.localStorage, HTMLElement: window.HTMLElement });
  for (const file of readdirSync(dir).filter((name) => name.endsWith(".css"))) {
    const style = document.createElement("style");
    style.textContent = readFileSync(join(dir, file), "utf8");
    document.head.append(style);
  }
  const parts = await import(join(dir, "entry.js"));
  const unmount = await parts.run();
  try {
    const button = document.querySelector("#host");
    if (!button || button.closest(".chirality") || window.getComputedStyle(button).color !== "rgb(19, 91, 47)") {
      throw new Error("Engine styling reached the host button");
    }
    const panes = [...document.querySelectorAll("[data-thread]")];
    if (panes.length !== 2 || new Set(panes.map((p) => p.dataset.thread)).size !== 2 || panes.some((p) => !p.querySelector(".chirality textarea"))) {
      throw new Error("The packed parts did not mount two distinct conversations");
    }
  } finally {
    unmount();
    window.close();
  }
}
