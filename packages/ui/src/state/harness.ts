import type { Account, Harness, HarnessAction, HarnessState, Model, Snapshot } from "../engine/types";

export const harnessNames: Record<Harness, string> = {
  codex: "Codex",
  antigravity: "Antigravity",
  claudeCode: "Claude Code",
};

const key = "chirality.harness";

export function harnessState(snapshot: Snapshot, harness: Harness): HarnessState | undefined {
  return snapshot.harnesses.find((h) => h.harness === harness);
}

/** The person's account with the harness's supplier. */
export function accountOf(snapshot: Snapshot, harness: Harness): Account {
  return harnessState(snapshot, harness)?.account ?? { state: "unknown" };
}

/** The models the harness lists before any thread. */
export function modelsOf(snapshot: Snapshot, harness: Harness): Model[] {
  return harnessState(snapshot, harness)?.models ?? [];
}

/** The harness has a usable installation. */
export function isReady(snapshot: Snapshot, harness: Harness) {
  return harnessState(snapshot, harness)?.install.state === "ready";
}

/** Managed releases have three unsigned 64-bit components without leading zeroes. */
function releaseParts(version: string) {
  const parts = version.split(".");
  if (parts.length !== 3 || !parts.every((part) => /^(0|[1-9][0-9]{0,19})$/.test(part))) return null;
  const numbers = parts.map(BigInt);
  return numbers.every((n) => n < 2n ** 64n) ? numbers : null;
}

/** A previous release can remain in the shared folder below this engine's minimum. */
export function meetsMinimum(version: string, minimum: string) {
  const release = releaseParts(version);
  const floor = releaseParts(minimum);
  if (!release || !floor) return false;
  for (let i = 0; i < release.length; i++) {
    if (release[i] !== floor[i]) return release[i] > floor[i];
  }
  return true;
}

/** The harnesses a new thread can use, in the engine's order. */
export function readyHarnesses(snapshot: Snapshot): Harness[] {
  return snapshot.harnesses.filter((h) => h.install.state === "ready").map((h) => h.harness);
}

/** Why a harness's installation cannot run, or null when it is ready or still being checked. */
export function installProblem(state: HarnessState | undefined): string | null {
  if (!state) return null;
  const name = harnessNames[state.harness];
  switch (state.install.state) {
    case "notInstalled":
      return `${name} is not installed.`;
    case "incompatible":
      return `${name} ${state.install.version} needs ${state.install.minimum} or later.`;
    case "failed":
      return state.install.message;
    case "checking":
    case "ready":
      return null;
  }
}

/** A ready installation's runtime failure, which a retry can clear; else null. */
export function runtimeProblem(state: HarnessState | undefined): string | null {
  return state?.install.state === "ready" && state.runtime.state === "failed" ? state.runtime.message : null;
}

/** A harness's installation in a few words: its version, or why it has none. */
export function installText(state: HarnessState): string {
  switch (state.install.state) {
    case "ready":
      return state.install.version;
    case "checking":
      return "Checking…";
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
  if (ready.includes("codex") && (accountOf(snapshot, "codex").state !== "signedOut" || natives.length === 0)) return "codex";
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
  return harnessState(snapshot, harness)?.capabilities.actions.includes(action) ?? false;
}

/** The harness runs now: its threads can be followed and controlled whatever its installation says of a later start. */
export function isLive(state: HarnessState | undefined) {
  return state?.runtime.state === "running";
}

/** A running Codex has a turn under way or a request waiting on the person: Stop and the answer must stay at hand. */
export function hasLiveWork(snapshot: Snapshot) {
  if (!isLive(harnessState(snapshot, "codex"))) return false;
  const codex = new Set(snapshot.threads.filter((t) => t.harness === "codex").map((t) => t.id));
  const waiting = ["working", "needsApproval", "needsAnswer"];
  return snapshot.threads.some((t) => codex.has(t.id) && waiting.includes(t.status.state)) || snapshot.pending.some((p) => codex.has(p.thread));
}

/** The workspace can be used: a native harness is ready or running, or Codex is ready or running and the
 * person is not signed out of it, or a running Codex has live work. */
export function canWork(snapshot: Snapshot) {
  const usable = snapshot.harnesses.filter((h) => h.install.state === "ready" || isLive(h)).map((h) => h.harness);
  if (usable.some((h) => h !== "codex")) return true;
  const account = accountOf(snapshot, "codex").state;
  return (usable.includes("codex") && account !== "signedOut" && account !== "signingIn") || hasLiveWork(snapshot);
}
