import { useMemo } from "react";

import type { FileDiff, FileOperation } from "../engine/types";
import { shortPath } from "../state/selectors";
import { parseDiff } from "./unifiedDiff";
import "./styles/diff.css";

type Patch = { diff: string; path?: string; operation?: FileOperation | null };

// Only a standalone diff string implies unified diff syntax.
function operationOf(props: Patch) {
  return "path" in props || "operation" in props ? props.operation ?? null : undefined;
}

export function PatchPath({ file, root }: { file: FileDiff; root?: string }) {
  const { operation } = file;
  return (
    <>
      {operation?.kind === "add" && "Add "}
      {operation?.kind === "delete" && "Delete "}
      <span>{shortPath(file.path, root)}</span>
      {operation?.kind === "update" && operation.moveTo && <> → <span>{shortPath(operation.moveTo, root)}</span></>}
    </>
  );
}

export function DiffStat(props: Patch) {
  const { diff } = props;
  const operation = operationOf(props);
  const { added, removed } = useMemo(() => parseDiff(diff, operation), [diff, operation]);
  return <Counts added={added} removed={removed} />;
}

/** Each version of a file has its own operation and hunk numbering. */
export function FileStats({ files }: { files: FileDiff[] }) {
  let added = 0;
  let removed = 0;
  for (const file of files) {
    const part = parseDiff(file.diff, file.operation ?? null);
    added += part.added;
    removed += part.removed;
  }
  return <Counts added={added} removed={removed} />;
}

function Counts({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="diff-stat">
      {added > 0 && <span className="diff-stat-add">+{added}</span>}
      {removed > 0 && <span className="diff-stat-del">−{removed}</span>}
    </span>
  );
}

/** A unified diff or a reported file operation. Pass null to keep unclassified text literal. */
export function Diff(props: Patch & { limit?: number }) {
  const { diff, limit } = props;
  const operation = operationOf(props);
  const { lines } = useMemo(() => parseDiff(diff, operation), [diff, operation]);
  const shown = limit ? lines.slice(0, limit) : lines;
  return (
    <div className="diff" role="table">
      {shown.map((line, i) =>
        line.kind === "hunk" ? (
          i === 0 && !line.text ? null : (
            <div key={i} className="diff-hunk" role="row">
              {line.text || " "}
            </div>
          )
        ) : (
          <div key={i} className={"diff-line diff-" + line.kind} role="row">
            <span className="diff-no">{line.old ?? ""}</span>
            <span className="diff-no">{line.new ?? ""}</span>
            <span className="diff-sign">{line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}</span>
            <span className="diff-text">{line.text}</span>
          </div>
        ),
      )}
      {shown.length < lines.length && <div className="diff-more">…</div>}
    </div>
  );
}
