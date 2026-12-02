import { useId, useState } from "react";

import type { Answer, FormField, FormValue, Request, RequestId } from "../../engine/types";
import { useStoreHandle } from "../../state/store";

function valid(field: FormField, value: FormValue | undefined) {
  if (!value) return !field.required;
  if (field.input.kind === "many" && value.kind === "many") {
    return value.ids.length >= field.input.min && (field.input.max === null || value.ids.length <= field.input.max);
  }
  return field.input.kind === value.kind;
}

export function NativeForm({ id, request }: { id: RequestId; request: Extract<Request, { kind: "form" }> }) {
  const store = useStoreHandle();
  const group = useId();
  const [answers, setAnswers] = useState(() => new Map<string, FormValue>(
    request.fields.filter((f) => f.required && f.input.kind === "many").map((f) => [f.id, { kind: "many", ids: [] }]),
  ));
  const [sent, setSent] = useState(false);
  const complete = request.fields.every((field) => valid(field, answers.get(field.id)));
  const set = (field: FormField, value?: FormValue) => setAnswers((previous) => {
    const next = new Map(previous);
    if (value) next.set(field.id, value);
    else next.delete(field.id);
    return next;
  });
  const answer = (response: Answer) => {
    if (sent) return;
    setSent(true);
    void store.attempt(() => store.engine.answer(id, response)).finally(() => setSent(false));
  };

  return (
    <form className="ask ask--question native-form" role="dialog" aria-label={request.title} onSubmit={(e) => {
      e.preventDefault();
      if (complete) answer({ kind: "form", values: Object.fromEntries(answers) });
    }}>
      <div className="ask-head">{request.title}</div>
      {request.fields.map((field) => {
        const input = field.input;
        const value = answers.get(field.id);
        const selected = value?.kind === "many" ? value.ids : [];
        return (
          <fieldset key={field.id} className="native-field" disabled={sent}>
            <legend>{field.label}{field.required ? "" : " (optional)"}</legend>
            {input.kind === "text" ? (
              <input type="text" aria-label={field.label} value={value?.kind === "text" ? value.value : ""}
                onChange={(e) => set(field, e.target.value ? { kind: "text", value: e.target.value } : undefined)} />
            ) : (
              <div className="ask-options">
                {input.choices.map((option) => (
                  <label key={option.id}>
                    {input.kind === "one" ? (
                      <input type="radio" name={group + field.id} checked={value?.kind === "one" && value.id === option.id}
                        onChange={() => set(field, { kind: "one", id: option.id })} />
                    ) : (
                      <input type="checkbox" checked={selected.includes(option.id)}
                        disabled={!selected.includes(option.id) && input.max !== null && selected.length >= input.max}
                        onChange={(e) => {
                          const ids = e.target.checked ? [...selected, option.id] : selected.filter((v) => v !== option.id);
                          set(field, ids.length || field.required ? { kind: "many", ids } : undefined);
                        }} />
                    )}
                    {option.label}
                  </label>
                ))}
                {!field.required && value?.kind === "one" && <button className="quiet" type="button" onClick={() => set(field)}>Clear</button>}
              </div>
            )}
          </fieldset>
        );
      })}
      <div className="ask-actions">
        <button className="primary" disabled={sent || !complete}>Answer</button>
        <button type="button" disabled={sent} onClick={() => answer({ kind: "decline" })}>Decline</button>
      </div>
    </form>
  );
}
