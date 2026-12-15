// Harness states as the engine gives them, for the fake engine, scenes and tests.
import type { EngineError, Harness, HarnessCapabilities, HarnessOption, HarnessState, InstallState, ThreadSummary, TurnSettings } from "../engine/types";
import { harnessNames } from "../state/harness";

const capabilities: Record<Harness, HarnessCapabilities> = {
  codex: {
    actions: ["send", "stop", "approve", "question", "resume", "steer", "attach", "mention", "fork", "revert", "rename", "archive", "signIn", "signOut"],
    settings: ["model", "effort", "access"],
    sessionSettings: false,
    toolPreApproval: true,
    externalMcpAuth: true,
  },
  antigravity: { actions: ["send", "stop", "approve", "question", "resume", "signIn"], settings: ["model", "effort", "mode"], sessionSettings: true, toolPreApproval: false, externalMcpAuth: false },
  claudeCode: { actions: ["send", "stop", "approve", "question", "resume", "signIn"], settings: ["model", "effort", "permissionMode"], sessionSettings: true, toolPreApproval: true, externalMcpAuth: true },
};

const versions: Record<Harness, string> = { codex: "0.174.0", antigravity: "1.5.22", claudeCode: "2.1.337" };

/** Each harness's Minimum and Tested Version, as the engine reports them. */
const records: Record<Harness, string> = { codex: "0.174.0", antigravity: "1.5.22", claudeCode: "2.1.337" };

/** A ready installation of the harness at its Tested Version. */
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
    minimumVersion: records[harness],
    testedVersion: records[harness],
    account: { state: "unknown" },
    models: [],
    ...patch[harness],
  }));
}

/** What each channel offers the fake: a version past the Tested Version. */
const offered: Record<Harness, string> = { codex: "0.175.0", antigravity: "1.5.23", claudeCode: "2.1.338" };

const invalid = (message: string) => Promise.reject({ kind: "invalid", message });

/** Scripted selections live with the session. The ordinary thread summary
 * omits Claude Code's Full access, including in the first thread event. */
export function savedSettings(harness: Harness, settings: TurnSettings): TurnSettings {
  if (!capabilities[harness].sessionSettings) return structuredClone(settings);
  const values = { ...settings.values };
  if (values.permissionMode === "bypassPermissions") delete values.permissionMode;
  return { access: "unknown", values };
}

export class FakeSessions {
  private live = new WeakMap<ThreadSummary, TurnSettings>();

  private select(thread: ThreadSummary, settings: TurnSettings, sending: boolean) {
    const previous = this.live.get(thread) ?? thread.settings;
    const values = { ...previous?.values, ...settings.values };
    if (thread.harness === "claudeCode" && sending && values.permissionMode === "bypassPermissions" && !settings.values.permissionMode) {
      values.permissionMode = "default";
    }
    const full = thread.harness === "claudeCode" && values.permissionMode === "bypassPermissions";
    const selected: TurnSettings = { access: full ? "fullAccess" : "unknown", values };
    this.live.set(thread, selected);
    thread.settings = savedSettings(thread.harness, selected);
    return selected;
  }

  begin(thread: ThreadSummary, settings: TurnSettings): TurnSettings {
    if (capabilities[thread.harness].sessionSettings) return this.select(thread, settings, true);
    thread.settings = savedSettings(thread.harness, settings);
    return settings;
  }

  options(thread: ThreadSummary, settings?: TurnSettings): HarnessOption[] {
    const supported = capabilities[thread.harness].settings;
    if (settings && Object.keys(settings.values).some((key) => !supported.some((s) => s === key))) {
      throw { kind: "invalid", message: "This setting is unavailable for the selected harness." } satisfies EngineError;
    }
    const current = settings ? this.select(thread, settings, false) : this.live.get(thread) ?? thread.settings;
    return Object.entries(current?.values ?? {}).flatMap(([id, value]) =>
      value === undefined ? [] : [{ id, label: id, current: value, choices: [{ id: value, label: value }] }],
    );
  }

  matches(thread: ThreadSummary, settings: TurnSettings): boolean {
    const current = this.live.get(thread);
    if (!current || Object.entries(settings.values).some(([key, value]) => current.values[key] !== value)) return false;
    return current.values.permissionMode !== "bypassPermissions" || settings.values.permissionMode === "bypassPermissions";
  }
}

/** The fake engine's install, update, cancel, roll back and apply: each changes the harness
 * as the engine does, published through `publish`. */
export class FakeHarnessOps {
  private cancelled = new Set<Harness>();

  constructor(
    private states: () => HarnessState[],
    private publish: (state: HarnessState) => void,
    private wait: (ms: number) => Promise<void>,
  ) {}

  private state(harness: Harness) {
    return this.states().find((s) => s.harness === harness)!;
  }

  private change(harness: Harness, patch: Partial<HarnessState>) {
    const state = Object.assign(this.state(harness), patch);
    if (state.harness === "codex") {
      const install = state.install;
      state.pendingRestart = state.runningVersion !== null && install.state === "ready" && install.version !== state.runningVersion;
    }
    this.publish(structuredClone(state));
  }

  async check() {
    for (const state of this.states()) {
      const install = state.install;
      if (!state.managed || (install.state !== "ready" && install.state !== "incompatible")) continue;
      const updateAvailable = install.version === offered[state.harness] ? null : offered[state.harness];
      this.change(state.harness, { install: { ...install, updateAvailable }, operation: state.operation?.state === "failed" ? null : state.operation });
    }
  }

  async install(harness: Harness, update: boolean) {
    const state = this.state(harness);
    const name = harnessNames[harness];
    if (!state.managed) return invalid(`${name} is not managed by this application.`);
    if (state.operation && state.operation.state !== "failed") return invalid(`${name} is already being installed.`);
    const before = state.install;
    if (update && before.state !== "ready" && before.state !== "incompatible") return invalid(`${name} is not installed.`);
    if (!update && before.state === "ready") return invalid(`${name} is already installed.`);
    void this.run(harness, update ? offered[harness] : null, before);
  }

  private async run(harness: Harness, toVersion: string | null, before: InstallState) {
    const total = 48_000_000;
    this.cancelled.delete(harness);
    for (let bytes = 0; bytes <= total; bytes += 12_000_000) {
      if (this.cancelled.delete(harness)) return this.change(harness, { operation: null });
      this.change(harness, { operation: toVersion ? { state: "updating", toVersion, bytes, total } : { state: "installing", bytes, total } });
      await this.wait(400);
    }
    const version = toVersion ?? offered[harness];
    const rollbackVersion = "version" in before ? before.version : null;
    this.change(harness, { install: { state: "ready", version, path: `/harnesses/${harness}/${version}`, updateAvailable: null, rollbackVersion }, operation: null });
  }

  async cancel(harness: Harness) {
    if (!this.state(harness).managed) return invalid(`${harnessNames[harness]} is not managed by this application.`);
    if (this.state(harness).operation?.state === "installing" || this.state(harness).operation?.state === "updating") this.cancelled.add(harness);
  }

  async rollback(harness: Harness) {
    const state = this.state(harness);
    const install = state.install;
    if (!state.managed) return invalid(`${harnessNames[harness]} is not managed by this application.`);
    if ((install.state !== "ready" && install.state !== "incompatible") || !install.rollbackVersion) return invalid(`${harnessNames[harness]} has no version to roll back to.`);
    const version = install.rollbackVersion;
    const updateAvailable = offered[harness] === version ? null : offered[harness];
    this.change(harness, { install: { state: "ready", version, path: `/harnesses/${harness}/${version}`, rollbackVersion: install.version, updateAvailable }, operation: null });
  }

  async apply(harness: Harness) {
    const state = this.state(harness);
    if (harness !== "codex" || !state.pendingRestart) return;
    if (!("version" in state.install)) return;
    this.change(harness, { runningVersion: state.install.version });
  }
}
