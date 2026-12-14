import { useEffect, useState } from "react";

import type { Answer, PendingRequest } from "../../engine/types";
import { useProjectRoot, useScopedConversation, useStoreHandle } from "../../state/store";
import { web } from "../conversation/Markdown";
import { Diff, DiffStat, PatchPath } from "../Diff";
import { Icon } from "../Icon";
import { RequestFrom } from "./RequestFrom";
import { forShortcut } from "./shortcuts";

const headings = { command: "Run this command?", fileChange: "Make these changes?", permissions: "Allow more access?" } as const;

/** An approval in the composer area: Allow, Decline, or one more press for the rest. */
export function Approval({ pending }: { pending: PendingRequest }) {
  const store = useStoreHandle();
  const root = useProjectRoot();
  const [more, setMore] = useState(false);
  const [sent, setSent] = useState(false);
  const request = pending.request;

  const answer = (a: Answer) => {
    if (sent) return;
    setSent(true);
    void store.attempt(() => store.engine.answer(pending.id, a)).then(() => setSent(false));
  };

  const scoped = useScopedConversation();
  useEffect(() => {
    if (scoped) return;
    const keys = (e: KeyboardEvent) => {
      if (request.kind === "choice" || request.kind === "form" || request.kind === "url" || !forShortcut(e)) return;
      if (e.key === "Enter" && !e.metaKey) answer({ kind: "allow" });
      else if (e.key === "Escape") answer({ kind: "decline" });
    };
    document.addEventListener("keydown", keys);
    return () => document.removeEventListener("keydown", keys);
  });

  if (request.kind === "question" || request.kind === "form") return null;
  if (request.kind === "choice") return (
    <div className="ask ask--approval" role="dialog" aria-label={request.title}>
      <div className="ask-head">{request.title}</div>
      {request.detail && <pre className="ask-command">{request.detail}</pre>}
      <div className="ask-actions">
        {request.options.map((option) => (
          <button key={option.id} disabled={sent} onClick={() => answer({ kind: "choice", id: option.id })}>{option.label}</button>
        ))}
      </div>
    </div>
  );
  if (request.kind === "url") return (
    <div className="ask ask--approval" role="dialog" aria-label={request.title}>
      <div className="ask-head">
        {request.title}
        <RequestFrom pending={pending} />
      </div>
      <pre className="ask-command">{request.url}</pre>
      <div className="ask-actions">
        {web(request.url) && (
          <button className="primary" disabled={sent} onClick={() => {
            void store.attempt(() => store.host.openUrl(request.url));
            answer({ kind: "allow" });
          }}>
            Open
          </button>
        )}
        <button disabled={sent} onClick={() => answer({ kind: "decline" })}>
          Decline
        </button>
        <button className="quiet" disabled={sent} onClick={() => answer({ kind: "cancel" })}>
          Decline and stop
        </button>
      </div>
    </div>
  );
  return (
    <div className="ask ask--approval" role="dialog" aria-label={headings[request.kind]}>
      <div className="ask-head">
        {headings[request.kind]}
        <RequestFrom pending={pending} />
      </div>
      {request.reason && <div className="ask-reason">{request.reason}</div>}
      {request.kind === "command" && (
        <pre className="ask-command">
          <Icon name="terminal" /> {request.command}
        </pre>
      )}
      {request.kind === "fileChange" && (
        <div
          className="ask-files"
          role="region"
          aria-label="Proposed changes"
          tabIndex={0}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === "Escape") e.stopPropagation();
          }}
        >
          {request.files.map((f) => (
            <div key={f.path} className="ask-file">
              <div className="ask-file-head">
                <span className="mono"><PatchPath file={f} root={root} /></span>
                <DiffStat diff={f.diff} operation={f.operation ?? null} />
              </div>
              <Diff diff={f.diff} operation={f.operation ?? null} />
            </div>
          ))}
        </div>
      )}
      <div className="ask-actions">
        <button className="primary" disabled={sent} onClick={() => answer({ kind: "allow" })}>
          Allow
        </button>
        <button disabled={sent} onClick={() => answer({ kind: "decline" })}>
          Decline
        </button>
        {more ? (
          <>
            <button className="quiet" disabled={sent} onClick={() => answer({ kind: "allowForSession" })}>
              {request.kind === "command" ? "Always allow this command" : "Allow for this session"}
            </button>
            <button className="quiet" disabled={sent} onClick={() => answer({ kind: "cancel" })}>
              Decline and stop
            </button>
          </>
        ) : (
          <button className="quiet" aria-label="More choices" onClick={() => setMore(true)}>
            <Icon name="more" />
          </button>
        )}
      </div>
    </div>
  );
}
