// Source-comment hygiene for safety-scan.mjs: in every tracked Rust,
// TypeScript and JavaScript file outside COMMENT_CHECK_EXCLUDED, comments
// carry no deferral marker (RULES.marker), no lint or type suppression
// without its reason, no commented-out code and no workflow or session
// references. Step warrants (`Warrant:`) are check metadata, not references.

import { lexJs } from './js-imports.mjs';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';
import { COMMENT_CHECK_EXCLUDED } from './comment-exclusions.mjs';

const RUST = /\.rs$/;
const JS = /\.(?:ts|tsx|mts|cts|js|mjs|cjs)$/;

export const RULES = {
  marker: 'deferral or workaround marker',
  suppression: 'suppression without a reason',
  code: 'commented-out code',
  reference: 'workflow or session reference',
};

const MARKER = /\b(TODO|FIXME|HACK|XXX|WORKAROUND|DEPRECATED)\b/i;
const REFERENCES = [
  /\bPR\s*#\d+/i,
  /\bDEL-\d{2}-\d{2}\b/,
  /\bSOW-\d{3}\b/,
  /\b(?:review[- ])?round\s+\d+\b/i,
];
const WARRANT = /^Warrant:/;

// Directives the tools read only at a comment's start; the ESLint name is
// written in pieces, so the router does not take this file for a suppression.
const ESLINT_OFF = ['eslint', 'disable'].join('-');
const ESLINT = new RegExp(`^${ESLINT_OFF}(?:-next-line|-line)?\\b(.*)$`);
const TS = /^@ts-(?:ignore|expect-error|nocheck)\b(.*)$/;

// A comment line that is a statement or a brace of code.
const CODE = [
  /^(?:let|const|var|return|use|import|export|pub(?:\([^)]*\))?|fn|function|impl|struct|enum|mod|await|throw)\s.*[;{]$/,
  /^(?:if|for|while|match|switch)\b.*\{$/,
  /^\}?\s*else\b.*\{$/,
  /^[A-Za-z_$][\w$]*(?:(?:\.|::)[A-Za-z_$][\w$]*)*(?:\(.*\)|\s*\??\.\s*\w+\(.*\))(?:\??\s*)?;$/,
  /^[A-Za-z_$][\w$.]*(?:\[[^\]]*\])?\s*(?:[-+*/|&]?=)\s*[^=].*;$/,
  /^[}\])]+[;,]?$/,
  /^#!?\[[A-Za-z_][\w:]*(?:\(.*\))?\]$/,
];

// Rust lint attributes, in code with comments and strings blanked.
const RUST_LINT_ATTR = /#\s*!?\s*\[\s*(?:allow|expect|cfg_attr\s*\([^\]]*?\b(?:allow|expect)\s*\()/g;

export function isExcluded(file, excluded = COMMENT_CHECK_EXCLUDED) {
  return excluded.some((p) => (p.endsWith('/') ? file.startsWith(p) : file === p));
}

export function isChecked(file) {
  return RUST.test(file) || JS.test(file);
}

function lineAt(starts, index) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= index) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) if (text[i] === '\n') starts.push(i + 1);
  return starts;
}

// Each comment of `text` as lines `{ line, text, doc }`, its syntax removed.
export function commentLines(file, text) {
  const spans = [];
  const collect = (start, end) => spans.push([start, end]);
  let code = null;
  if (RUST.test(file)) code = stripRustCommentsAndStrings(text, collect);
  else if (JS.test(file)) lexJs(text, collect);
  else return { code, lines: [] };
  const starts = lineStarts(text);
  const lines = [];
  for (const [start, end] of spans) {
    const raw = text.slice(start, end);
    const block = raw.startsWith('/*');
    const doc = block ? /^\/\*[*!](?!\/)/.test(raw) : /^\/\/[/!]/.test(raw);
    const body = block ? raw.slice(2, raw.endsWith('*/') ? -2 : undefined) : raw.replace(/^\/\/[/!]?/, '');
    const first = lineAt(starts, start);
    body.split('\n').forEach((l, k) => {
      const t = (block ? l.replace(/^[*!]?\s*\*?/, '') : l).trim();
      if (t) lines.push({ line: first + k, text: t, doc });
    });
  }
  return { code, lines };
}

function bareRustAttributes(text, code) {
  const starts = lineStarts(code);
  const source = text.split('\n');
  const out = [];
  RUST_LINT_ATTR.lastIndex = 0;
  let m;
  while ((m = RUST_LINT_ATTR.exec(code)) !== null) {
    const open = code.indexOf('[', m.index);
    let depth = 0;
    let end = open;
    for (; end < code.length; end += 1) {
      if (code[end] === '[') depth += 1;
      else if (code[end] === ']' && --depth === 0) break;
    }
    if (!/\breason\s*=/.test(code.slice(open, end))) {
      const line = lineAt(starts, m.index);
      out.push({ line, rule: 'suppression', detail: source[line - 1].trim().slice(0, 80) });
    }
  }
  return out;
}

// Every comment problem of `file` (its path) holding `text`.
export function checkComments(file, text) {
  if (!isChecked(file)) return [];
  const { code, lines } = commentLines(file, text);
  const out = [];
  for (const { line, text: t, doc } of lines) {
    const marker = MARKER.exec(t);
    if (marker) out.push({ line, rule: 'marker', detail: marker[1] });
    if (!WARRANT.test(t)) {
      const ref = REFERENCES.map((re) => re.exec(t)).find(Boolean);
      if (ref) out.push({ line, rule: 'reference', detail: ref[0] });
    }
    const eslint = ESLINT.exec(t);
    if (eslint && !/\s--\s*\S/.test(eslint[1])) out.push({ line, rule: 'suppression', detail: `${ESLINT_OFF} without -- <reason>` });
    const ts = TS.exec(t);
    if (ts && ts[1].replace(/^[\s:-]+/, '') === '') out.push({ line, rule: 'suppression', detail: `${t.split(/\s/)[0]} without a reason` });
    if (!doc && CODE.some((re) => re.test(t))) out.push({ line, rule: 'code', detail: t.length > 60 ? `${t.slice(0, 57)}...` : t });
  }
  if (code !== null) out.push(...bareRustAttributes(text, code));
  return out.sort((a, b) => a.line - b.line);
}

export function formatProblem(file, p) {
  return `${file}:${p.line}: ${RULES[p.rule]}: ${p.detail}`;
}
