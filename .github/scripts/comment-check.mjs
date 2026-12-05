// Source-comment hygiene for safety-scan.mjs: in every tracked Rust,
// TypeScript and JavaScript file outside COMMENT_CHECK_EXCLUDED, comments
// carry no deferral marker (RULES.marker), no lint or type suppression
// without its reason, no commented-out code and no workflow or session
// references, and each Rust `allow` or `expect` gives a non-empty reason.
// Step warrants (`Warrant:`) are check metadata in `.github/` files only.

import { jsCommentSpans } from './js-comments.mjs';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';
import { COMMENT_CHECK_EXCLUDED } from './comment-exclusions.mjs';

const RUST = /\.rs$/;
const JS = /\.(?:ts|tsx|mts|cts|js|jsx|mjs|cjs)$/;
const JSX = /\.(?:tsx|jsx)$/;
const CHECK_METADATA = '.github/';

export const RULES = {
  marker: 'deferral or workaround marker',
  suppression: 'suppression without a reason',
  code: 'commented-out code',
  reference: 'workflow or session reference',
};

const MARKER = /\b(TODO|FIXME|HACK|XXX|WORKAROUND|DEPRECATED)\b/i;
// Sessions and turns are product terms here, so only narration of the
// author's own session counts as a reference.
const REFERENCES = [
  /\bPR\s*#\d+/i,
  /\bDEL-\d{2}-\d{2}\b/,
  /\bSOW-\d{3}\b/,
  /\breview[- ]round\s*\d+\b/i,
  /\bround\s+\d+\s+(?:of\s+)?(?:reviews?|audits?|findings)\b/i,
  /\b(?:first|second|third|final|last) (?:review|audit) round\b/i,
  /\bin this (?:agent |review |chat )?session\b/i,
  /\b(?:earlier|previous|prior|last) (?:agent|review|chat|coding) (?:session|turn)\b/i,
  /\b(?:in|during) (?:the|a|an) (?:earlier|previous|prior) turn\b/i,
];
const WARRANT = /^Warrant:/;

// Directives the tools read only at a comment's start; the ESLint name is
// written in pieces, so the router does not take this file for a suppression.
const ESLINT_OFF = ['eslint', 'disable'].join('-');
const ESLINT = new RegExp(`^${ESLINT_OFF}(?:-next-line|-line)?\\b(.*)$`);
const TS = /^@ts-(?:ignore|expect-error|nocheck)\b(.*)$/;

const KEYWORD = /^(?:let|const|var|return|use|import|export|pub(?:\([^)]*\))?|fn|function|impl|struct|enum|mod|await|throw|type|interface|class|async|static|unsafe|yield|break|continue|match|if|for|while|switch|else|try|loop)\b/;
const PROSE_RUN = /\b[A-Za-z_]\w*\s+[A-Za-z_]\w*\b/;
const CODE_PUNCT = /[(=.:?[]/;
// A keyword line is code only with code syntax after it, so prose that
// starts with `while` or `for` and wraps onto `;` is not.
const KEYWORD_SYNTAX = /[(=:.?[<>!&|"{]/;
const BARE_STATEMENT = /^(?:break|continue|return)\s*;$/;

// A comment line that is a statement, a block opener or a closer of code.
export function isCode(t) {
  if (/^[}\])]+[;,)]*$/.test(t) || /^#!?\[[A-Za-z_][\w:]*(?:\(.*\))?\]$/.test(t)) return true;
  if (!/[;{]$/.test(t)) return false;
  const bare = t.replace(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`[^`]*`/g, '""');
  if (/^\}\s*else\b/.test(bare) || BARE_STATEMENT.test(bare)) return true;
  if (KEYWORD.test(bare)) return KEYWORD_SYNTAX.test(bare);
  return CODE_PUNCT.test(bare) && !PROSE_RUN.test(bare);
}

// Rust lint attributes and, within one, each lint clause.
const RUST_ATTR = /#\s*!?\s*\[\s*(allow|expect|cfg_attr)\s*\(/g;
const LINT_CLAUSE = /\b(?:allow|expect)\s*\(/g;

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

// `text` with each span's characters but line breaks turned to spaces.
function masked(text, spans) {
  const chars = text.split('');
  for (const [s, e] of spans) for (let k = s; k < e; k += 1) if (chars[k] !== '\n') chars[k] = ' ';
  return chars.join('');
}

// The comments of `text` as lines `{ line, text, doc }` (syntax removed),
// their spans, and for Rust the string spans.
export function commentLines(file, text) {
  let spans = [];
  const strings = [];
  if (RUST.test(file)) stripRustCommentsAndStrings(text, (s, e) => spans.push([s, e]), (s, e) => strings.push([s, e]));
  else if (JS.test(file)) spans = jsCommentSpans(text, { jsx: JSX.test(file) });
  else return { spans, strings, lines: [] };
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
  return { spans, strings, lines };
}

// The text a Rust string literal holds: escapes read, a raw string as written.
export function rustStringValue(lit) {
  const m = /^[bc]?(r?)#*"([\s\S]*?)"#*$/.exec(lit);
  if (!m) return undefined;
  if (m[1]) return m[2];
  return m[2].replace(/\\(?:\n\s*|x([0-9a-fA-F]{2})|u\{([0-9a-fA-F]{1,6})\}|(.))/g, (_, x, u, c) => {
    if (x) return String.fromCharCode(parseInt(x, 16));
    if (u) return String.fromCodePoint(parseInt(u, 16));
    if (c === undefined) return '';
    return { n: '\n', t: '\t', r: '\r', 0: '\0' }[c] ?? c;
  });
}

// The index of the bracket closing the one at `open`, or the end.
function closing(code, open) {
  const pair = { '[': ']', '(': ')' }[code[open]];
  let depth = 0;
  for (let k = open; k < code.length; k += 1) {
    if (code[k] === code[open]) depth += 1;
    else if (code[k] === pair && --depth === 0) return k;
  }
  return code.length;
}

// Each `allow(...)` or `expect(...)` clause whose `reason` is missing or blank.
function bareRustAttributes(text, comments, strings) {
  const code = masked(text, [...comments, ...strings]);
  const literal = new Map(strings.map(([s, e]) => [s, text.slice(s, e)]));
  const starts = lineStarts(text);
  const source = text.split('\n');
  const out = [];
  RUST_ATTR.lastIndex = 0;
  let m;
  while ((m = RUST_ATTR.exec(code)) !== null) {
    const open = code.indexOf('[', m.index);
    const end = closing(code, open);
    const clauses = [];
    if (m[1] === 'cfg_attr') {
      LINT_CLAUSE.lastIndex = m.index + m[0].length;
      let c;
      while ((c = LINT_CLAUSE.exec(code)) !== null && c.index < end) clauses.push(c.index);
    } else {
      clauses.push(m.index + m[0].indexOf(m[1]));
    }
    for (const at of clauses) {
      const paren = code.indexOf('(', at);
      const body = code.slice(paren, closing(code, paren));
      const r = /\breason\s*=/.exec(body);
      let p = r ? paren + r.index + r[0].length : -1;
      while (p !== -1 && /\s/.test(text[p] ?? '')) p += 1;
      const lit = literal.get(p);
      const value = lit === undefined ? undefined : rustStringValue(lit);
      if (value === undefined || value.replace(/\0/g, '').trim() === '') {
        const line = lineAt(starts, at);
        out.push({ line, rule: 'suppression', detail: source[line - 1].trim().slice(0, 80) });
      }
    }
    RUST_ATTR.lastIndex = Math.max(RUST_ATTR.lastIndex, end);
  }
  return out;
}

// Every comment problem of `file` (its path) holding `text`.
export function checkComments(file, text) {
  if (!isChecked(file)) return [];
  const { spans, strings, lines } = commentLines(file, text);
  const warrants = file.startsWith(CHECK_METADATA);
  const out = [];
  for (const { line, text: t, doc } of lines) {
    const marker = MARKER.exec(t);
    if (marker) out.push({ line, rule: 'marker', detail: marker[1] });
    if (!(warrants && WARRANT.test(t))) {
      const ref = REFERENCES.map((re) => re.exec(t)).find(Boolean);
      if (ref) out.push({ line, rule: 'reference', detail: ref[0] });
    }
    const eslint = ESLINT.exec(t);
    if (eslint && !/\s--\s*\S/.test(eslint[1])) out.push({ line, rule: 'suppression', detail: `${ESLINT_OFF} without -- <reason>` });
    const ts = TS.exec(t);
    if (ts && ts[1].replace(/^[\s:-]+/, '') === '') out.push({ line, rule: 'suppression', detail: `${t.split(/\s/)[0]} without a reason` });
    if (!doc && isCode(t)) out.push({ line, rule: 'code', detail: t.length > 60 ? `${t.slice(0, 57)}...` : t });
  }
  if (RUST.test(file)) out.push(...bareRustAttributes(text, spans, strings));
  return out.sort((a, b) => a.line - b.line);
}

export function formatProblem(file, p) {
  return `${file}:${p.line}: ${RULES[p.rule]}: ${p.detail}`;
}
