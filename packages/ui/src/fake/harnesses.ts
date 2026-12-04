// Harness states as the engine gives them, for the fake engine, scenes and tests.
import type { Harness, HarnessAction, HarnessState, InstallState } from "../engine/types";

const capabilities: Record<Harness, HarnessAction[]> = {
  codex: ["send", "stop", "approve", "question", "resume", "steer", "attach", "mention", "fork", "revert", "rename", "archive"],
  antigravity: ["send", "stop", "approve", "question", "resume"],
  claudeCode: ["send", "stop", "approve", "question", "resume"],
};

const versions: Record<Harness, string> = { codex: "0.171.0", antigravity: "1.5.23", claudeCode: "2.1.332" };

/** A ready installation of the harness at its reference version. */
export const readyInstall = (harness: Harness): InstallState => ({
  state: "ready",
  version: versions[harness],
  path: `/harnesses/${harness}/${versions[harness]}`,
  updateAvailable: null,
  rollbackVersion: null,
});

/** All three harnesses, in the engine's order: those named ready, the others not installed. */
export function harnessStates(ready: Harness[] = ["codex"], patch: Partial<Record<Harness, Partial<HarnessState>>> = {}): HarnessState[] {
  return (["codex", "antigravity", "claudeCode"] as const).map((harness) => ({
    harness,
    managed: true,
    install: ready.includes(harness) ? readyInstall(harness) : { state: "notInstalled" },
    operation: null,
    runtime: { state: "idle" },
    runningVersion: null,
    pendingRestart: false,
    capabilities: capabilities[harness],
    ...patch[harness],
  }));
}
