import type { Harness, HarnessAction, HarnessState, Snapshot } from "../engine/types";

export const harnessNames: Record<Harness, string> = {
  codex: "Codex",
  antigravity: "Antigravity",
  claudeCode: "Claude Code",
};

const key = "chirality.harness";

export function harnessState(snapshot: Snapshot, harness: Harness): HarnessState | undefined {
  return snapshot.harnesses.find((h) => h.harness === harness);
}

/** The harness has a usable installation. */
export function isReady(snapshot: Snapshot, harness: Harness) {
  return harnessState(snapshot, harness)?.install.state === "ready";
}

/** The harnesses a new thread can use, in the engine's order. */
export function readyHarnesses(snapshot: Snapshot): Harness[] {
  return snapshot.harnesses.filter((h) => h.install.state === "ready").map((h) => h.harness);
}

/** Why a harness cannot run now, or null: its installation, or its runtime's failure. */
export function harnessProblem(state: HarnessState | undefined): string | null {
  if (!state) return null;
  const name = harnessNames[state.harness];
  switch (state.install.state) {
    case "notInstalled":
      return `${name} is not installed.`;
    case "incompatible":
      return `${name} ${state.install.version} needs ${state.install.minimum} or later.`;
    case "failed":
      return state.install.message;
    case "ready":
      return state.runtime.state === "failed" ? state.runtime.message : null;
  }
}

/** A harness's installation in a few words: its version, or why it has none. */
export function installText(state: HarnessState): string {
  switch (state.install.state) {
    case "ready":
      return state.install.version;
    case "notInstalled":
      return "Not installed";
    case "incompatible":
      return `${state.install.version}, needs ${state.install.minimum} or later`;
    case "failed":
      return state.install.message;
  }
}

/** The remembered harness when it is ready; else Codex when ready and not signed out; else the first ready. */
export function defaultHarness(snapshot: Snapshot): Harness {
  const ready = readyHarnesses(snapshot);
  try {
    const saved = localStorage.getItem(key);
    const match = ready.find((h) => h === saved);
    if (match) return match;
  } catch {
    // Storage may be disabled in an embedded webview.
  }
  const natives = ready.filter((h) => h !== "codex");
  if (ready.includes("codex") && (snapshot.account.state !== "signedOut" || natives.length === 0)) return "codex";
  return natives[0] ?? "codex";
}

export function rememberHarness(harness: Harness) {
  try {
    localStorage.setItem(key, harness);
  } catch {
    // The choice still applies to this thread.
  }
}

export function supports(snapshot: Snapshot, harness: Harness, action: HarnessAction) {
  return harnessState(snapshot, harness)?.capabilities.includes(action) ?? false;
}

/** The workspace can be used: a native harness is ready, or Codex is ready and the person is not signed out of it. */
export function canWork(snapshot: Snapshot) {
  const ready = readyHarnesses(snapshot);
  if (ready.some((h) => h !== "codex")) return true;
  const account = snapshot.account.state;
  return ready.includes("codex") && account !== "signedOut" && account !== "signingIn";
}
