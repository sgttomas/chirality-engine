// The person's last choice of model, reasoning level and access, remembered.
import type { Access, Model, TurnSettings } from "../engine/types";

const key = "chirality.turnSettings";

export function remembered(): Partial<TurnSettings> {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "{}") as Partial<TurnSettings>;
  } catch {
    return {};
  }
}

export function remember(settings: TurnSettings) {
  try {
    localStorage.setItem(key, JSON.stringify(settings));
  } catch {
    // Not kept; the next start uses the defaults.
  }
}

/** Settings that the current models accept, preferring what was chosen before: the model and its
 * reasoning level as the selections `model` and `effort`, and a known access level. */
export function resolveSettings(models: Model[], wanted: Partial<TurnSettings> | null | undefined): TurnSettings {
  const chosen = wanted?.values ?? {};
  const model = models.find((m) => m.id === chosen.model) ?? models.find((m) => m.isDefault) ?? models[0];
  const effort = chosen.effort && model?.efforts.includes(chosen.effort) ? chosen.effort : (model?.defaultEffort ?? model?.efforts[0] ?? null);
  const access: Access = wanted?.access && wanted.access !== "unknown" ? wanted.access : "ask";
  return { access, values: { model: model?.id ?? "", ...(effort ? { effort } : {}) } };
}
