import type { FileOperation } from "../engine/types";

export interface DiffLine {
  kind: "add" | "del" | "context" | "hunk" | "raw";
  text: string;
  old?: number;
  new?: number;
}

export interface ParsedDiff {
  lines: DiffLine[];
  added: number;
  removed: number;
}

/** A standalone diff can supply its own headers. Pass null for a supplier item with no known operation. */
export function parseDiff(diff: string, operation?: FileOperation | null): ParsedDiff {
  const text = diff === "" ? [] : diff.replace(/\n$/, "").split("\n");
  if (operation?.kind === "add") {
    return { lines: text.map((t, i) => ({ kind: "add", text: t, new: i + 1 })), added: text.length, removed: 0 };
  }
  if (operation?.kind === "delete") {
    return { lines: text.map((t, i) => ({ kind: "del", text: t, old: i + 1 })), added: 0, removed: text.length };
  }
  const literal = (): ParsedDiff => ({ lines: text.map((t) => ({ kind: "raw", text: t })), added: 0, removed: 0 });
  if (operation === null) return literal();

  const lines: DiffLine[] = [];
  let added = 0;
  let removed = 0;
  let oldNo = 0;
  let newNo = 0;
  let inHunk = false;
  for (const raw of text) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)\r?$/.exec(raw);
    if (hunk) {
      inHunk = true;
      oldNo = Number(hunk[1]);
      newNo = Number(hunk[2]);
      lines.push({ kind: "hunk", text: hunk[3].trim() });
    } else if (!inHunk) {
      if (!/^(?:--- |\+\+\+ |diff --git |index )/.test(raw)) return literal();
    } else if (raw.startsWith("+")) {
      lines.push({ kind: "add", text: raw.slice(1), new: newNo++ });
      added++;
    } else if (raw.startsWith("-")) {
      lines.push({ kind: "del", text: raw.slice(1), old: oldNo++ });
      removed++;
    } else if (raw.startsWith(" ") || raw === "") {
      lines.push({ kind: "context", text: raw.slice(1), old: oldNo++, new: newNo++ });
    } else {
      lines.push({ kind: "raw", text: raw });
    }
  }
  return inHunk ? { lines, added, removed } : literal();
}
