import { useId, useState } from "react";

import type { Answer, FormField, FormValue, Request, RequestId } from "../../engine/types";
import { useStoreHandle } from "../../state/store";

function valid(field: FormField, value: FormValue | undefined) {
  if (!value) return !field.required;
  switch (field.input.kind) {
    case "many":
      return value.kind === "many" && value.ids.length >= field.input.min && (field.input.max === null || value.ids.length <= field.input.max);
    case "oneOrText":
      return value.kind === "one" || (value.kind === "text" && !!value.value.trim());
    case "manyOrText":
      if (value.kind === "text") return !!value.value.trim();
      if (value.kind === "manyWithText") return value.ids.length > 0 && !!value.text.trim();
      return value.kind === "many" && value.ids.length > 0;
    case "number": {
      if (value.kind !== "number" || !/^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(value.value)) return false;
      const { integer, min, max } = field.input;
      const n = Number(value.value);
      return (!integer || /^-?\d+$/.test(value.value)) && (min === null || n >= min) && (max === null || n <= max);
    }
    default:
      return field.input.kind === value.kind;
  }
}

function multipleAnswer(ids: string[], text: string): FormValue | undefined {
  if (ids.length) return text ? { kind: "manyWithText", ids, text } : { kind: "many", ids };
  return text ? { kind: "text", value: text } : undefined;
}

function Field({ field, value, set }: { field: FormField; value?: FormValue; set(value?: FormValue): void }) {
  const group = useId();
  const { input } = field;
  if (input.kind === "boolean") return (
    <fieldset className="native-field">
      <label>
        <input type="checkbox" checked={value?.kind === "boolean" && value.value} onChange={(e) => set({ kind: "boolean", value: e.target.checked })} />
        {field.label}{field.required ? "" : " (optional)"}
      </label>
    </fieldset>
  );
  if (input.kind === "number") return (
    <fieldset className="native-field">
      <legend>{field.label}{field.required ? "" : " (optional)"}</legend>
      <input type="number" step={input.integer ? 1 : "any"} min={input.min ?? undefined} max={input.max ?? undefined} aria-label={field.label}
        value={value?.kind === "number" ? value.value : ""}
        onChange={(e) => set(e.target.value.trim() ? { kind: "number", value: e.target.value.trim() } : undefined)} />
    </fieldset>
  );
  const own = value?.kind === "text" ? value.value : value?.kind === "manyWithText" ? value.text : "";
  const selected = value?.kind === "many" || value?.kind === "manyWithText" ? value.ids : [];
  const custom = input.kind === "text" || input.kind === "oneOrText" || input.kind === "manyOrText";
  const textChanged = (text: string) => {
    if (input.kind === "manyOrText") set(multipleAnswer(selected, text));
    else set(text ? { kind: "text", value: text } : undefined);
  };
  return (
    <fieldset className="native-field">
      <legend>{field.label}{field.required ? "" : " (optional)"}</legend>
      {input.kind !== "text" && (
        <div className="ask-options">
          {input.choices.map((option) => (
            <label key={option.id}>
              {input.kind === "one" || input.kind === "oneOrText" ? (
                <input type="radio" name={group} checked={value?.kind === "one" && value.id === option.id}
                  onChange={() => set({ kind: "one", id: option.id })} />
              ) : (
                <input type="checkbox" checked={selected.includes(option.id)}
                  disabled={input.kind === "many" && !selected.includes(option.id) && input.max !== null && selected.length >= input.max}
                  onChange={(e) => {
                    const ids = e.target.checked ? [...selected, option.id] : selected.filter((v) => v !== option.id);
                    if (input.kind === "manyOrText") set(multipleAnswer(ids, own));
                    else set(ids.length || field.required ? { kind: "many", ids } : undefined);
                  }} />
              )}
              {option.label}
            </label>
          ))}
          {!field.required && value?.kind === "one" && <button className="quiet" type="button" onClick={() => set()}>Clear</button>}
        </div>
      )}
      {custom && <input type="text" aria-label={input.kind === "text" ? field.label : "Your answer"}
        placeholder={input.kind === "text" ? undefined : "Your answer"} value={own} onChange={(e) => textChanged(e.target.value)} />}
    </fieldset>
  );
}

export function NativeForm({ id, request }: { id: RequestId; request: Extract<Request, { kind: "form" }> }) {
  const store = useStoreHandle();
  const [answers, setAnswers] = useState(() => new Map<string, FormValue>(
    request.fields.flatMap((f): [string, FormValue][] => {
      if (f.default) return [[f.id, f.default]];
      if (!f.required) return [];
      if (f.input.kind === "many") return [[f.id, { kind: "many", ids: [] }]];
      return f.input.kind === "boolean" ? [[f.id, { kind: "boolean", value: false }]] : [];
    }),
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
      <fieldset className="native-fields" disabled={sent}>
        {request.fields.map((field) => <Field key={field.id} field={field} value={answers.get(field.id)} set={(value) => set(field, value)} />)}
      </fieldset>
      <div className="ask-actions">
        <button className="primary" disabled={sent || !complete}>Answer</button>
        <button type="button" disabled={sent} onClick={() => answer({ kind: "decline" })}>Decline</button>
      </div>
    </form>
  );
}
