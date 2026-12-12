import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { it } from "vitest";

// Typecheck the calls Node runs in each headless webview with that app's
// generated commands and the very same EngineClient.
it.each([
  ["turn.ts", "src/engine/commands.ts"],
  ["ipc/probe.ts", "../../crates/tauri/tests/ipc/commands.ts"],
])("typechecks %s against its own registry", (entry, commands) => {
  const root = mkdtempSync(join(tmpdir(), "ipc-"));
  try {
    for (const file of ["client.ts", "types.ts", "bindings"]) {
      cpSync(join("src/engine", file), join(root, file), { recursive: true });
    }
    cpSync(commands, join(root, "commands.ts"));
    cpSync(join("../../crates/tauri/tests", entry), join(root, "app.ts"));
    execFileSync("node_modules/.bin/tsc", [
      "--ignoreConfig", "--noEmit", "--strict", "--target", "es2022",
      "--module", "esnext", "--moduleResolution", "bundler", join(root, "app.ts"),
    ], { stdio: "inherit" });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
