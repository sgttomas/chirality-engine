import type { Access, Model, TurnSettings } from "../../engine/types";
import { Dropdown } from "./Dropdown";

type Level = Exclude<Access, "unknown">;
const accessNames: Record<Level, string> = { readOnly: "Read only", ask: "Ask", fullAccess: "Full access" };
const accessDetail: Record<Level, string> = {
  readOnly: "Reads; asks before anything else",
  ask: "Works in the project; asks to go further",
  fullAccess: "Never asks",
};
const efforts: Record<string, string> = { minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "Extra high" };
const effortName = (e: string) => efforts[e] ?? e;

/** Model, reasoning level and access, on one line. */
export function Controls({ models, settings, onChange }: { models: Model[]; settings: TurnSettings; onChange(s: TurnSettings): void }) {
  const chosen = settings.values.model ?? "";
  const effort = settings.values.effort ?? null;
  const model = models.find((m) => m.id === chosen);
  const access: Level = settings.access === "unknown" ? "ask" : settings.access;
  const values = (id: string, level: string | null) => ({ model: id, ...(level ? { effort: level } : {}) });
  return (
    <>
      <Dropdown
        title="Model"
        label={model?.name ?? chosen}
        value={chosen}
        options={models.map((m) => ({ value: m.id, label: m.name }))}
        onPick={(id) => {
          const next = models.find((m) => m.id === id)!;
          const kept = effort && next.efforts.includes(effort) ? effort : next.defaultEffort;
          onChange({ ...settings, values: values(id, kept) });
        }}
      />
      {model && model.efforts.length > 0 && (
        <Dropdown
          title="Reasoning"
          label={effort ? effortName(effort) : "Reasoning"}
          value={effort}
          options={model.efforts.map((e) => ({ value: e, label: effortName(e) }))}
          onPick={(next) => onChange({ ...settings, values: values(chosen, next) })}
        />
      )}
      <Dropdown
        title="Access"
        label={<span className={`access access--${access}`}>{accessNames[access]}</span>}
        value={access}
        wide
        options={(Object.keys(accessNames) as Level[]).map((a) => ({ value: a, label: accessNames[a], detail: accessDetail[a] }))}
        onPick={(next) => onChange({ ...settings, access: next })}
      />
    </>
  );
}
