// The PR router's triggers (a)–(f), as DEL-01-01's ScopeOfWork.md lists
// them. Each reads one changed file and returns the reasons it sets.

import path from 'node:path';
import { STRUCTURE_PATH, homesOf, interfacePaths, tokenMatches } from './product-structure.mjs';

const TEST_PATH = [
  /(?:^|\/)tests?\//,
  /(?:^|\/)testkit\//,
  /(?:^|\/)fixtures?\//,
  /(?:^|\/)__snapshots__\//,
  /(?:^|\/)[^/]*_tests?\.rs$/,
  /(?:^|\/)tests?\.rs$/,
  /\.(?:test|spec)\.[cm]?[jt]sx?$/,
  /\.test-helpers\.[cm]?[jt]sx?$/,
  /(?:^|\/)test-setup\.[cm]?[jt]sx?$/,
  /\.snap$/,
];
const EXPECTED_DATA = [
  /(?:^|\/)fixtures?\//,
  /(?:^|\/)__snapshots__\//,
  /\.snap$/,
  /(?:^|\/)(?:tests?|testkit|testing)\/(?:.*\/)?[^/]+\.(?:json|ndjson|jsonl|txt|toml|ya?ml|csv)$/,
];
const RUST = /\.rs$/;
const JS = /\.[cm]?[jt]sx?$/;
const RUST_ASSERTION = /(?:\b(?:debug_|prop_)?assert(?:_\w+)?!|#\s*\[\s*should_panic\b)/;
const JS_ASSERTION = /(?:\bexpect(?:TypeOf)?\s*\(|\bassert(?:\.\w+)?\s*\(|^\s*\.(?:not\.|resolves\.|rejects\.)*to[A-Z]\w*\s*\()/;

const SUPPRESSIONS = [
  { name: '#[ignore]', re: /#\s*\[\s*ignore\b/ },
  { name: '#![allow(...)]', re: /#\s*!\s*\[\s*(?:allow|expect)\s*\(/ },
  { name: '#[allow(...)]', re: /#\s*\[\s*(?:allow|expect)\s*\(|#\s*!?\s*\[\s*cfg_attr\s*\(.*\b(?:allow|expect)\s*\(/ },
  { name: '.skip', re: /\.skip\b/, js: true },
  { name: '.only', re: /\.only\b/, js: true },
  { name: '.todo', re: /\.todo\b/, js: true },
  { name: 'eslint-disable', re: /eslint-disable/ },
  { name: '@ts-ignore', re: /@ts-ignore\b/ },
  { name: '@ts-expect-error', re: /@ts-expect-error\b/ },
  { name: '@ts-nocheck', re: /@ts-nocheck\b/ },
];

const STANDING_FILES = new Set(['AGENTS.md', 'CLAUDE.md', 'SPEC.md']);
const STANDING_DIR = 'docs/';

export const isTestPath = (file) => TEST_PATH.some((re) => re.test(file));
export const isExpectedData = (file) => EXPECTED_DATA.some((re) => re.test(file));

function reason(trigger, file, detail, line = 0) {
  return { trigger, file, line, detail };
}

function ranges(numbers) {
  const out = [];
  for (const n of numbers) {
    const last = out[out.length - 1];
    if (last && n === last[1] + 1) last[1] = n;
    else out.push([n, n]);
  }
  return out.map(([a, b]) => (a === b ? `${a}` : `${a}-${b}`)).join(', ');
}

function isComment(text) {
  return /^\s*(?:\/\/|\/\*|\*|#(?![!\[]))/.test(text) || text.trim() === '';
}

// Lines of `lines` with no identical (trimmed) partner in `others`: a line
// moved or re-indented is not removed or added.
function unpaired(lines, others) {
  const pool = new Map();
  for (const o of others) pool.set(o.text.trim(), (pool.get(o.text.trim()) ?? 0) + 1);
  return lines.filter((l) => {
    const key = l.text.trim();
    const n = pool.get(key) ?? 0;
    if (n > 0) {
      pool.set(key, n - 1);
      return false;
    }
    return true;
  });
}

// (a) a test, fixture or gate weakened or deleted.
export function triggerA(change) {
  const { path: file, status } = change;
  const out = [];
  if (file.startsWith('.github/')) out.push(reason('a', file, 'edit under .github/'));
  if (status === 'D' && (isTestPath(file) || isExpectedData(file))) {
    out.push(reason('a', file, 'test or fixture deleted'));
    return out;
  }
  if (status !== 'A' && isExpectedData(file)) out.push(reason('a', file, 'fixture or expected data changed'));
  const removed = unpaired(change.removed, change.added).filter((l) => !isComment(l.text));
  if (isTestPath(file) && (RUST.test(file) || JS.test(file))) {
    if (removed.length > 0) {
      out.push(reason('a', file, `test code removed or changed at base lines ${ranges(removed.map((l) => l.line))}`, removed[0].line));
    }
    return out;
  }
  const assertion = RUST.test(file) ? RUST_ASSERTION : JS.test(file) ? JS_ASSERTION : null;
  if (assertion) {
    const lost = removed.filter((l) => assertion.test(l.text));
    if (lost.length > 0) {
      out.push(reason('a', file, `assertion removed or changed at base lines ${ranges(lost.map((l) => l.line))}`, lost[0].line));
    }
  }
  return out;
}

// (b) an added suppression marker.
export function triggerB(change) {
  const file = change.path;
  if (file.endsWith('.md')) return [];
  const out = [];
  for (const l of unpaired(change.added, change.removed)) {
    for (const s of SUPPRESSIONS) {
      if (s.js && !JS.test(file)) continue;
      if (s.re.test(l.text)) out.push(reason('b', file, `adds ${s.name} at line ${l.line}`, l.line));
    }
  }
  return out;
}

// (c) the structure, or a file an Interface names in DefinedBy or Routed with.
export function triggerC(change, structures) {
  const file = change.path;
  const out = new Map();
  if (file === STRUCTURE_PATH) out.set('structure', reason('c', file, 'product structure edited'));
  for (const s of structures) {
    for (const p of interfacePaths(s)) {
      if (tokenMatches(p.token, file)) {
        const detail = `${p.interface} ${p.role} \`${p.token}\``;
        out.set(detail, reason('c', file, detail));
      }
    }
  }
  return [...out.values()];
}

const ENTRY = /^\s*[-*]\s+\*\*((?:AC|VER)-\d+)\*\*/;
const ENTRY_NAMES = { AC: 'acceptance criterion', VER: 'verification entry' };

// Labels each line of a ScopeOfWork.md that belongs to an acceptance
// criterion, a verification entry or a row of the matrix.
export function scopeEntries(text) {
  const labels = new Map();
  let current = null;
  let inMatrix = false;
  (text ?? '').split('\n').forEach((line, i) => {
    const n = i + 1;
    if (/^#{1,6}\s/.test(line)) {
      current = null;
      inMatrix = /matrix/i.test(line);
      return;
    }
    if (line.trim().startsWith('|')) {
      current = null;
      if (inMatrix) labels.set(n, 'matrix row');
      return;
    }
    const m = ENTRY.exec(line);
    if (m) {
      current = `${ENTRY_NAMES[m[1].split('-')[0]]} ${m[1]}`;
      labels.set(n, current);
      return;
    }
    if (line.trim() === '' || /^\s*[-*]\s/.test(line)) {
      current = null;
      return;
    }
    if (current) labels.set(n, current);
  });
  return labels;
}

// (d) an acceptance criterion, verification entry or matrix row of a ScopeOfWork.md.
export function triggerD(change, baseText, headText) {
  const file = change.path;
  if (path.posix.basename(file) !== 'ScopeOfWork.md') return [];
  const base = scopeEntries(baseText);
  const head = scopeEntries(headText);
  const hits = new Map();
  const note = (label, side, line) => {
    const key = label === 'matrix row' ? `${label}@${side}${line}` : label;
    if (!hits.has(key)) hits.set(key, { label, side, line });
  };
  for (const l of change.removed) if (base.has(l.line)) note(base.get(l.line), 'base ', l.line);
  for (const l of change.added) if (head.has(l.line)) note(head.get(l.line), '', l.line);
  return [...hits.values()].map((h) => reason('d', file, `${h.label} edited at ${h.side}line ${h.line}`, h.line));
}

// (e) a file whose home is a Module marked HighConsequence: yes.
export function triggerE(change, structures) {
  const out = new Map();
  for (const s of structures) {
    for (const home of homesOf(s, change.path)) {
      const m = home.module && s.modules.find((x) => x.id === home.module);
      if (m?.highConsequence) out.set(m.id, reason('e', change.path, `home ${m.id} is HighConsequence: yes`));
    }
  }
  return [...out.values()];
}

// (f) standing rules and the product's meaning.
export function triggerF(change) {
  const file = change.path;
  if (STANDING_FILES.has(file) || file.startsWith(STANDING_DIR)) {
    return [reason('f', file, 'edits standing rules or the product meaning')];
  }
  return [];
}
