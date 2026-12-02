import { useCallback, useEffect, useRef, useState } from "react";

import type { Harness, HarnessOption, HarnessSettings, ProjectId, ThreadId } from "../../engine/types";
import { describe, useStoreHandle } from "../../state/store";
import { Dropdown } from "./Dropdown";

type Menu =
  | { state: "loading" }
  | { state: "ready"; options: HarnessOption[] }
  | { state: "failed"; message: string };

/** Changing a native option can change the other choices the session offers. */
export function useHarnessOptions(project: ProjectId, thread: ThreadId | null, harness: Harness, busy: boolean) {
  const store = useStoreHandle();
  const { engine } = store;
  const [menu, setMenu] = useState<Menu>({ state: "loading" });
  const latest = useRef(0);
  const load = useCallback(async (settings?: HarnessSettings) => {
    const ticket = ++latest.current;
    setMenu({ state: "loading" });
    try {
      if (!engine.harnessOptions) throw new Error("Harness settings are unavailable.");
      const options = await engine.harnessOptions(project, harness, thread, settings);
      if (ticket === latest.current) {
        setMenu({ state: "ready", options });
        if (thread && store.get().thread === thread && !store.get().model?.views[thread]) void store.reload(thread);
      }
    } catch (e) {
      if (ticket === latest.current) setMenu({ state: "failed", message: describe(e) });
    }
  }, [store, engine, project, thread, harness]);

  useEffect(() => {
    if (harness !== "codex" && !busy) void load();
    return () => { latest.current++; };
  }, [harness, busy, load]);

  return { menu, load };
}

export function HarnessControls({ menu, load }: ReturnType<typeof useHarnessOptions>) {
  if (menu.state === "loading") return <span className="faint" role="status">Loading settings…</span>;
  if (menu.state === "failed") return (
    <div className="harness-error" role="alert">
      <span>{menu.message}</span>
      <button className="quiet" onClick={() => void load()}>Retry</button>
    </div>
  );
  return <>{menu.options.map((option) => (
    <Dropdown
      key={option.id}
      title={option.label}
      value={option.current}
      label={option.choices.find((c) => c.id === option.current)?.label ?? option.label}
      options={option.choices.map((c) => ({ key: c.id, value: c.id, label: c.label }))}
      onPick={(id) => void load({ values: { [option.id]: id } })}
    />
  ))}</>;
}
