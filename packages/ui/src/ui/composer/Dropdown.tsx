import { useEffect, useRef, useState, type ReactNode } from "react";

export interface Option<T> {
  value: T;
  label: string;
  /** Unique among the options; the label when unset. */
  key?: string;
  /** Shown beside the label. */
  tag?: ReactNode;
  detail?: string;
  /** A second thing to do with the option, beside it. */
  action?: { text: string; label: string; onClick(): void };
}

/** A compact control that opens a list above it: a listbox, or with `actions` a list of buttons,
 * each option's action beside it. */
export function Dropdown<T>(props: {
  label: ReactNode;
  title: string;
  options: Option<T>[];
  value: T | null;
  onPick(value: T): void;
  onOpen?(): void;
  header?: ReactNode;
  wide?: boolean;
  actions?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    // Escape closes it, back to the control that opened it.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  const toggle = () => {
    if (!open) props.onOpen?.();
    setOpen(!open);
  };
  const item = (o: Option<T>) => {
    const selected = o.value === props.value;
    return (
      <button
        key={props.actions ? undefined : (o.key ?? o.label)}
        role={props.actions ? undefined : "option"}
        aria-selected={props.actions ? undefined : selected}
        aria-current={props.actions && selected ? "true" : undefined}
        className="menu-item"
        onClick={() => {
          props.onPick(o.value);
          setOpen(false);
        }}
      >
        <span className="dropdown-label">
          {o.label}
          {o.tag}
        </span>
        {o.detail && <span className="dropdown-detail">{o.detail}</span>}
      </button>
    );
  };
  return (
    <div className="dropdown" ref={root}>
      <button ref={trigger} className="quiet dropdown-button" title={props.title} aria-haspopup={props.actions ? undefined : "listbox"} aria-expanded={open} onClick={toggle}>
        {props.label}
      </button>
      {open && (
        <div className={`menu dropdown-menu ${props.wide ? "dropdown-menu--wide" : ""}`} role={props.actions ? "group" : "listbox"} aria-label={props.title}>
          {props.header}
          {props.actions
            ? props.options.map((o) => (
                <div key={o.key ?? o.label} className="dropdown-row">
                  {item(o)}
                  {o.action && (
                    <button className="quiet dropdown-action" aria-label={o.action.label} onClick={o.action.onClick}>
                      {o.action.text}
                    </button>
                  )}
                </div>
              ))
            : props.options.map(item)}
        </div>
      )}
    </div>
  );
}
