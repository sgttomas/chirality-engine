import type { Harness, HarnessAction, Snapshot } from "../engine/types";

export const harnessNames: Record<Harness, string> = {
  codex: "Codex",
  antigravity: "Antigravity",
  claudeCode: "Claude Code",
};

const key = "chirality.harness";

export function defaultHarness(snapshot: Snapshot): Harness {
  const configured = snapshot.harnesses ?? [];
  try {
    const saved = localStorage.getItem(key);
    if (saved === "codex") return saved;
    const match = configured.find((h) => h === saved);
    if (match) return match;
  } catch {
    // Storage may be disabled in an embedded webview.
  }
  return snapshot.account.state === "signedOut" || snapshot.codex.state === "failed" ? (configured[0] ?? "codex") : "codex";
}

export function rememberHarness(harness: Harness) {
  try {
    localStorage.setItem(key, harness);
  } catch {
    // The choice still applies to this thread.
  }
}

/** An absent capabilities table belongs to the original Codex-only API. */
export function supports(snapshot: Snapshot, harness: Harness, action: HarnessAction) {
  return snapshot.harnessCapabilities?.[harness]?.includes(action) ?? (harness === "codex");
}
