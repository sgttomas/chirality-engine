// The PR router's triggers (a)–(f), as the router's ScopeOfWork.md lists
// them. Each reads one changed file and returns the reasons it sets.

import path from 'node:path';
import { STRUCTURE_PATH, homesOf, interfacePaths, tokenMatches } from './product-structure.mjs';
import { lexJs } from './js-imports.mjs';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';
import { COMMENT_EXCLUSIONS_FILE } from './comment-exclusions.mjs';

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

// Suppression markers written in comments, read from each added line.
const COMMENT_MARKERS = [
  { name: 'eslint-disable', re: /eslint-disable/ },
  { name: '@ts-ignore', re: /@ts-ignore\b/ },
  { name: '@ts-expect-error', re: /@ts-expect-error\b/ },
  { name: '@ts-nocheck', re: /@ts-nocheck\b/ },
];
// Rust attributes, read across line breaks in code without comments or strings.
const RUST_MARKERS = [
  { name: '#[ignore]', re: /#\s*\[\s*ignore\b/g },
  { name: '#[cfg_attr(..., ignore)]', re: /#\s*!?\s*\[\s*cfg_attr\s*\([^\]]*?\bignore\b/g },
  { name: '#![allow(...)]', re: /#\s*!\s*\[\s*(?:allow|expect)\s*\(/g },
  { name: '#[allow(...)]', re: /#\s*\[\s*(?:allow|expect)\s*\(|#\s*!?\s*\[\s*cfg_attr\s*\([^\]]*?\b(?:allow|expect)\s*\(/g },
];
// Read in Rust code only: a mutant cargo-mutants never generates is one no
// test is asked to catch.
const RUST_ONLY_MARKERS = [
  { name: 'mutants::skip', re: /#\s*!?\s*\[\s*(?:cfg_attr\s*\([^\]]*?)?\bmutants\s*::\s*skip\b/g },
];
// A test runner's skip, focus or pending marker, read across line breaks in code.
const JS_MARKER = /(?<![A-Za-z0-9_$])(?:it|test|describe|suite|bench|context|specify)(?:\s*\.\s*[A-Za-z_$][\w$]*)*?\s*\.\s*(skip|skipIf|runIf|only|todo|fails)\b/g;
// Vitest also accepts options on the call and exposes skip() in its test context.
const JS_TEST_MARKER = /(?<![\w$])(skip|only|todo|fails|skipIf|runIf)(?=\s*[:(,}])/g;
// Brackets opened on these lines hold new tests, not an existing one.
const CONTAINER = { rust: /^\s*(?:(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+|impl\b)/, js: /(?<![A-Za-z0-9_$.])(?:describe|suite|context)\s*[.(]/ };
// A line that is only an anonymous callback's body opener: the call whose
// `(` directly encloses it, on a line above, decides what the body holds.
const CALLBACK = /^\s*(?:async\s+)?(?:(?:\([^()]*\)|[A-Za-z_$][\w$]*)(?:\s*:[^=]*)?\s*=>|function\s*\*?\s*\([^()]*\)(?:\s*:[^{]*)?)\s*\{\s*(?:\/\/.*)?$/;
const IMPORT_LINE = /^\s*(?:import\b|export\s*\{|(?:pub(?:\([^)]*\))?\s+)?use\s)/;

const MANIFEST = /(?:^|\/)(?:Cargo\.toml|Cargo\.lock|package\.json|package-lock\.json)$/;
function gateInput(file) {
  return MANIFEST.test(file) || file.startsWith('packages/ui/scripts/') ||
    /^(?:\.cargo\/|\.config\/|\.git(?:ignore|attributes)$)/.test(file) ||
    /(?:^|\/)(?:\.?clippy\.toml|rust-toolchain(?:\.toml)?|\.npmrc|tsconfig[^/]*\.json|(?:vite|vitest|eslint)\.config\.[cm]?[jt]s|test-setup\.ts)$/.test(file);
}

const GOVERNING = /^(?:docs|agents|workflows|execution)\//;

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

// Code of `text` with comments and strings blanked and lines kept, or null.
function codeOf(file, text) {
  if (typeof text !== 'string') return null;
  if (RUST.test(file)) return stripRustCommentsAndStrings(text);
  if (JS.test(file)) {
    const { code, strings } = lexJs(text);
    if (!isTestPath(file)) return code;
    // Restore quoted option keys only. Test names, messages and comments stay out.
    return code.replace(/"#(\d+)"(?=\s*:)/g, (key, i) => /^\w+$/.test(strings[i].value) ? strings[i].value : key);
  }
  return null;
}

// For each line (1-based), the brackets open at its start: `{ line, ch }` of each opener.
function openAt(code) {
  const at = [null, []];
  const stack = [];
  let line = 1;
  for (const c of code) {
    if (c === '\n') {
      line += 1;
      at[line] = stack.slice();
    } else if (c === '(' || c === '[' || c === '{') {
      stack.push({ line, ch: c });
    } else if (c === ')' || c === ']' || c === '}') {
      stack.pop();
    }
  }
  return at;
}

function lazy(get) {
  let done = false;
  let value;
  return () => {
    if (!done) [done, value] = [true, typeof get === 'function' ? get() : null];
    return value;
  };
}

// Changed lines inside a bracket opened on an unchanged line of `text`
// whose opening line passes `opener`.
function inside(file, text, changed, opener) {
  const code = codeOf(file, text);
  if (code === null || changed.length === 0) return [];
  const at = openAt(code);
  const lines = text.split('\n');
  const touched = new Set(changed.map((l) => l.line));
  return changed.filter((l) => (at[l.line] ?? []).some((open, k, all) => !touched.has(open.line) && opener(lines[open.line - 1] ?? '', k, all, touched, lines)));
}

// Only complete new test calls can be inserted without changing the surrounding suite.
function standaloneTests(added) {
  const blocks = [];
  let previous = -1;
  for (const { line, text } of added) {
    if (line !== previous + 1) blocks.push([]);
    blocks.at(-1).push(text);
    previous = line;
  }
  return blocks.every((block) => {
    let code = lexJs(block.join('\n')).code.trim();
    if (!code || /\b(?:vi|vitest)\s*\.\s*(?:mock|unmock|hoisted)\b/.test(code)) return false;
    while (code) {
      if (!/^(?:it|test)\s*\(\s*"#\d+"\s*,\s*(?:async\s*)?\(\s*\)\s*=>/.test(code)) return false;
      let depth = 1;
      let i = code.indexOf('(') + 1;
      for (; i < code.length && depth; i += 1) {
        if (code[i] === '(') depth += 1;
        if (code[i] === ')') depth -= 1;
      }
      if (depth || !/^\s*;/.test(code.slice(i))) return false;
      code = code.slice(i).replace(/^\s*;\s*/, '');
    }
    return true;
  });
}

// (a) a test, fixture or gate weakened or deleted. `texts.base`/`texts.head`
// give the file at each side for edits inside an existing test or assertion.
export function triggerA(change, texts = {}) {
  const { path: file, status } = change;
  const out = [];
  if (file.startsWith('.github/')) out.push(reason('a', file, 'edit under .github/'));
  if (gateInput(file)) out.push(reason('a', file, 'build or check configuration edited'));
  if (file === COMMENT_EXCLUSIONS_FILE) out.push(reason('a', file, 'comment-check exclusion list edited'));
  if (status === 'D' && (isTestPath(file) || isExpectedData(file))) {
    out.push(reason('a', file, 'test or fixture deleted'));
    return out;
  }
  if (status !== 'A' && isExpectedData(file)) out.push(reason('a', file, 'fixture or expected data changed'));
  if (!RUST.test(file) && !JS.test(file)) return out;
  const removed = change.removed.filter((l) => !isComment(l.text));
  const added = status === 'A' ? [] : change.added.filter((l) => !isComment(l.text));
  const head = lazy(texts.head);
  const base = lazy(texts.base);
  if (isTestPath(file)) {
    if (removed.length > 0) {
      out.push(reason('a', file, `test code removed or changed at base lines ${ranges(removed.map((l) => l.line))}`, removed[0].line));
    }
    const container = RUST.test(file) ? CONTAINER.rust : CONTAINER.js;
    // The innermost bracket opened on an unchanged line decides: a container
    // (or an import list) takes new tests; anything else is an existing one.
    // A line opening only a callback's body (`() => {` alone) passed straight
    // to a call defers one step, to that call's `(`: `describe(` above makes
    // the body a container. It never climbs out across a `{` body.
    const innermost = (text, k, all, touched, lines) => {
      for (let n = all.length - 1; n > k; n -= 1) if (!touched.has(all[n].line)) return false;
      const onlyBody = JS.test(file) && k > 0 && all[k].ch === '{' && all[k - 1].ch === '('
        && all.filter((o) => o.line === all[k].line).length === 1 && CALLBACK.test(text);
      const decides = onlyBody ? (lines[all[k - 1].line - 1] ?? '') : text;
      return !container.test(decides) && !IMPORT_LINE.test(decides);
    };
    const into = inside(file, added.length > 0 ? head() : null, added, innermost);
    if (into.length > 0) {
      out.push(reason('a', file, `test code inserted into an existing test at head lines ${ranges(into.map((l) => l.line))}`, into[0].line));
    }
    if (status !== 'A' && !removed.length && !into.length &&
        (change.removed.length || !change.added.length || !JS.test(file) || !standaloneTests(change.added))) {
      out.push(reason('a', file, 'existing test context changed'));
    }
    return out;
  }
  const assertion = RUST.test(file) ? RUST_ASSERTION : JS_ASSERTION;
  const inAssertion = (text) => assertion.test(text);
  const lost = removed.filter((l) => assertion.test(l.text));
  const within = inside(file, removed.length > lost.length ? base() : null, removed.filter((l) => !lost.includes(l)), inAssertion);
  const changedLines = [...lost, ...within].sort((x, y) => x.line - y.line);
  if (changedLines.length > 0) {
    out.push(reason('a', file, `assertion removed or changed at base lines ${ranges(changedLines.map((l) => l.line))}`, changedLines[0].line));
  }
  const grown = inside(file, added.length > 0 ? head() : null, added, inAssertion);
  if (grown.length > 0) {
    out.push(reason('a', file, `existing assertion changed at head lines ${ranges(grown.map((l) => l.line))}`, grown[0].line));
  }
  return out;
}

function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) if (text[i] === '\n') starts.push(i + 1);
  return starts;
}

function lineOf(starts, index) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= index) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

// The first added line each match of `re` in `code` spans, by marker name.
function spanHits(code, markers, addedLines) {
  const starts = lineStarts(code);
  const hits = [];
  for (const { name, re } of markers) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(code)) !== null) {
      const first = lineOf(starts, m.index);
      const last = lineOf(starts, m.index + m[0].length - 1);
      for (let n = first; n <= last; n += 1) {
        if (addedLines.has(n)) {
          hits.push({ name: name ?? `.${m[1]}`, line: n });
          break;
        }
      }
    }
  }
  return hits;
}

// (b) an added suppression marker. `texts.head` gives the head file, so a
// marker split across lines is read whole.
export function triggerB(change, texts = {}) {
  const file = change.path;
  if (file.endsWith('.md')) return [];
  const added = unpaired(change.added, change.removed);
  if (added.length === 0) return [];
  const hits = [];
  for (const l of added) {
    for (const s of COMMENT_MARKERS) if (s.re.test(l.text)) hits.push({ name: s.name, line: l.line });
  }
  const code = RUST.test(file) || JS.test(file) ? codeOf(file, lazy(texts.head)()) : null;
  const addedLines = new Set(added.map((l) => l.line));
  if (code !== null && RUST.test(file)) {
    const markers = [...RUST_MARKERS, ...RUST_ONLY_MARKERS];
    if (isTestPath(file)) markers.push({ name: 'conditional test compilation', re: /#\s*!?\s*\[\s*cfg(?:_attr)?\s*\(/g });
    hits.push(...spanHits(code, markers, addedLines));
  } else if (code !== null) {
    const markers = [{ re: JS_MARKER }];
    if (isTestPath(file)) markers.push({ re: JS_TEST_MARKER });
    hits.push(...spanHits(code, markers, addedLines));
  } else if (!JS.test(file)) {
    for (const l of added) {
      for (const s of RUST.test(file) ? [...RUST_MARKERS, ...RUST_ONLY_MARKERS] : RUST_MARKERS) if (new RegExp(s.re.source).test(l.text)) hits.push({ name: s.name, line: l.line });
    }
  }
  return hits.sort((x, y) => x.line - y.line).map((h) => reason('b', file, `adds ${h.name} at line ${h.line}`, h.line));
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
// criterion, a verification entry or a row of the matrix. An entry holds its
// continuation lines and anything indented under it, sub-bullets included.
export function scopeEntries(text) {
  const labels = new Map();
  let current = null;
  let indent = 0;
  let blank = false;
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
      indent = line.length - line.trimStart().length;
      blank = false;
      labels.set(n, current);
      return;
    }
    if (line.trim() === '') {
      blank = true;
      return;
    }
    const lead = line.length - line.trimStart().length;
    const bullet = /^\s*(?:[-*+]|\d+[.)])\s/.test(line);
    if (current && (lead > indent || (!bullet && !blank))) labels.set(n, current);
    else current = null;
    blank = false;
  });
  return labels;
}

// (d) Route the whole scope. Give more precise reasons for the entries we can identify.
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
  if (!hits.size) return [reason('d', file, 'scope edited')];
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

// Only the two list fields in an existing declaration are routine reconciliation.
function reconciliationOnly(change, texts) {
  if (change.status !== 'M' || !texts.base || !texts.head) return false;
  const outsideLists = (text) => {
    const keys = new Set();
    const kept = [];
    let list = false;
    for (const line of (text ?? '').split('\n')) {
      if (/^[^\s-]/.test(line)) {
        const key = /^([a-z_]+):(?:\s|$)/.exec(line)?.[1];
        if (!key || keys.has(key)) return null;
        keys.add(key);
        list = key === 'needs' || key === 'code_paths';
      }
      if (!list) kept.push(line);
    }
    return ['id', 'name', 'needs', 'code_paths'].every((key) => keys.has(key)) ? kept.join('\n') : null;
  };
  const before = outsideLists(texts.base());
  return before !== null && before === outsideLists(texts.head());
}

// (f) standing rules and the product's meaning.
export function triggerF(change, texts = {}) {
  const file = change.path;
  if (file === STRUCTURE_PATH || path.posix.basename(file) === 'ScopeOfWork.md') return [];
  if (/^execution\/PKG-\d+\/DEL-\d+-\d+\/deliverable\.yaml$/.test(file) && reconciliationOnly(change, texts)) return [];
  if (GOVERNING.test(file) || file.endsWith('.md') || /^(?:licen[cs]e|copying|notice)(?:[-_.]|$)/i.test(path.posix.basename(file))) {
    return [reason('f', file, 'edits standing rules or the product meaning')];
  }
  return [];
}
