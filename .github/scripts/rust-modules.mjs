// The Rust module graph of the changed product lines: the items a
// `#[cfg(test)]` attribute gates, the `mod` and `include!` declarations of a
// source file, and every file a crate's production targets compile.

import path from 'node:path';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';

const posix = path.posix;
const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*)?test\b[^\]]*\]/g;
const PATH_ATTR = /#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]/g;

function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) if (text.charCodeAt(i) === 10) starts.push(i + 1);
  return starts;
}

// 1-based line of offset `index`.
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

// The `}` closing the `{` at `open`, or -1.
function braceClose(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '{') depth += 1;
    else if (code[i] === '}' && (depth -= 1) === 0) return i;
  }
  return -1;
}

// The `]` closing the `[` at `open`, or -1.
function bracketClose(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '[') depth += 1;
    else if (code[i] === ']' && (depth -= 1) === 0) return i;
  }
  return -1;
}

// Past whitespace and further outer attributes from `i`.
function skipAttributes(code, i) {
  for (;;) {
    while (/\s/.test(code[i] ?? '')) i += 1;
    if (code[i] !== '#' || code[i + 1] === '!') return i;
    let open = i + 1;
    while (/\s/.test(code[open] ?? '')) open += 1;
    const close = code[open] === '[' ? bracketClose(code, open) : -1;
    if (close === -1) return i;
    i = close + 1;
  }
}

// Where the outer attributes and visibility of the item whose keyword is at `at` begin.
function itemStart(code, at) {
  let k = at;
  const vis = /pub\s*(?:\([^()]*\))?\s*$/.exec(code.slice(Math.max(0, at - 64), at));
  if (vis) k -= vis[0].length;
  for (;;) {
    let j = k - 1;
    while (j >= 0 && /\s/.test(code[j])) j -= 1;
    if (code[j] !== ']') return k;
    let depth = 0;
    for (; j >= 0; j -= 1) {
      if (code[j] === ']') depth += 1;
      else if (code[j] === '[' && (depth -= 1) === 0) break;
    }
    j -= 1;
    while (j >= 0 && /\s/.test(code[j])) j -= 1;
    if (code[j] !== '#') return k;
    k = j;
  }
}

// Offsets `[start, end]` in stripped code of each item `#[cfg(test)]` gates,
// `semi` when it ends at `;`. A `;` inside `()` or `[]` (an array type) does
// not end the item's header.
export function cfgTestSpans(code) {
  const spans = [];
  for (const m of code.matchAll(CFG_TEST)) {
    const from = skipAttributes(code, m.index + m[0].length);
    let depth = 0;
    let end = -1;
    let semi = false;
    for (let j = from; j < code.length; j += 1) {
      const c = code[j];
      if (c === '(' || c === '[') depth += 1;
      else if (c === ')' || c === ']') {
        if ((depth -= 1) < 0) break;
      } else if (depth === 0 && c === ';') {
        end = j;
        semi = true;
        break;
      } else if (depth === 0 && c === '{') {
        end = braceClose(code, j);
        break;
      } else if (depth === 0 && c === '}') break;
    }
    if (end !== -1) spans.push({ start: m.index, from, end, semi });
  }
  return spans;
}

// The items a `#[cfg(test)]` attribute gates in one Rust source: inline
// items as line ranges, and `mod name;` declarations as module files.
export function cfgTestItems(source) {
  const code = stripRustCommentsAndStrings(source);
  const starts = lineStarts(code);
  const raw = source.split('\n');
  const ranges = [];
  const modules = [];
  for (const s of cfgTestSpans(code)) {
    if (!s.semi) {
      ranges.push([lineOf(starts, s.start), lineOf(starts, s.end)]);
      continue;
    }
    const decl = /^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*$/.exec(code.slice(s.from, s.end).trim());
    if (!decl) continue;
    // Stripping keeps lines, not offsets: `#[path = "..."]` is read from the source's lines.
    const text = raw.slice(lineOf(starts, s.start) - 1, lineOf(starts, s.end)).join('\n');
    modules.push({ name: decl[1], path: [...text.matchAll(PATH_ATTR)].at(-1)?.[1] ?? null });
  }
  return { ranges, modules };
}

// The `mod` and `include!` declarations of one Rust source:
// `[{ kind: 'mod' | 'inline' | 'include', name, path, within: [inline module], test }]`.
export function moduleItems(source) {
  const code = stripRustCommentsAndStrings(source);
  const starts = lineStarts(code);
  const raw = source.split('\n');
  const tests = cfgTestSpans(code);
  const inTest = (at) => tests.some((s) => at >= s.start && at <= s.end);
  const items = [];
  const blocks = [];
  for (const m of code.matchAll(/(?<![A-Za-z0-9_])mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])/g)) {
    const open = m.index + m[0].length - 1;
    const begin = itemStart(code, m.index);
    const text = raw.slice(lineOf(starts, begin) - 1, lineOf(starts, m.index)).join('\n');
    const attrs = text.slice(0, text.lastIndexOf('mod'));
    const item = { kind: m[2] === '{' ? 'inline' : 'mod', name: m[1], path: [...attrs.matchAll(PATH_ATTR)].at(-1)?.[1] ?? null, at: m.index, test: inTest(m.index) };
    if (item.kind === 'inline') blocks.push({ name: m[1], open, close: braceClose(code, open) });
    items.push(item);
  }
  for (const m of code.matchAll(/(?<![A-Za-z0-9_])include\s*!\s*\(/g)) {
    const line = lineOf(starts, m.index);
    const lit = /include\s*!\s*\(\s*"([^"]+)"/.exec(raw.slice(line - 1, line + 1).join('\n'));
    if (lit) items.push({ kind: 'include', name: null, path: lit[1], at: m.index, test: inTest(m.index) });
  }
  return items.map(({ at, ...item }) => ({ ...item, within: blocks.filter((b) => b.open < at && (b.close === -1 || at < b.close)).map((b) => b.name) }));
}

// Where a file's `mod name;` declarations look: a crate root or `mod.rs`
// owns its directory, another file the directory named after it; a file
// loaded by `#[path]` or `include!` is looked up both ways.
function ownerDirs(file, loaded) {
  const dir = posix.dirname(file);
  const stem = posix.basename(file, '.rs');
  if (loaded === 'root' || stem === 'mod') return [dir];
  if (loaded === 'path') return [dir, posix.join(dir, stem)];
  return [posix.join(dir, stem)];
}

// The files one declaration of `file` names: `[{ file, loaded }]`.
export function declaredFiles(file, loaded, item) {
  if (item.kind === 'inline') return [];
  const owners = ownerDirs(file, loaded).map((o) => posix.join(o, ...item.within));
  const norm = (p) => posix.normalize(p);
  if (item.kind === 'include') return [{ file: norm(posix.join(posix.dirname(file), item.path)), loaded: 'path' }];
  if (item.path) {
    const bases = item.within.length === 0 ? [posix.dirname(file)] : owners;
    return bases.map((b) => ({ file: norm(posix.join(b, item.path)), loaded: 'path' }));
  }
  return owners.flatMap((o) => [
    { file: norm(posix.join(o, `${item.name}.rs`)), loaded: 'module' },
    { file: norm(posix.join(o, item.name, 'mod.rs')), loaded: 'module' },
  ]);
}

// The production targets of the crate at `dir`: its library, binaries and build script.
export function crateRoots(dir, manifest, files) {
  const roots = new Set(['src/lib.rs', 'src/main.rs', 'build.rs'].map((f) => posix.join(dir, f)));
  for (const f of files) {
    const rel = f.startsWith(`${dir}/src/bin/`) ? f.slice(dir.length + '/src/bin/'.length) : null;
    if (rel && (/^[^/]+\.rs$/.test(rel) || /^[^/]+\/main\.rs$/.test(rel))) roots.add(f);
  }
  let section = null;
  for (const rawLine of manifest.split('\n')) {
    const line = rawLine.replace(/\s#.*$|^#.*$/, '').trim();
    const header = /^\[\[?\s*([^\]]+?)\s*\]\]?$/.exec(line);
    if (header) {
      section = header[1];
      continue;
    }
    const value = /^(path|build)\s*=\s*["']([^"']+)["']$/.exec(line);
    if (value && ((value[1] === 'path' && ['lib', 'bin'].includes(section)) || (value[1] === 'build' && section === 'package'))) {
      roots.add(posix.normalize(posix.join(dir, value[2])));
    }
  }
  return [...roots];
}

// Inner `#![cfg(...)]` attributes that gate a whole file on `test`.
const FILE_CFG_TEST = /#\s*!\s*\[\s*cfg\s*\(([^\]]*)\]/g;
export function fileGatedOnTest(text) {
  const code = stripRustCommentsAndStrings(text);
  return [...code.matchAll(FILE_CFG_TEST)].some((m) => /\btest\b/.test(m[1].replace(/not\s*\(\s*test\s*\)/g, '')));
}

// Every tracked Rust file a production target of a workspace crate compiles,
// following each `mod` and `include!` not gated by `#[cfg(test)]`; a file
// gated on `test` as a whole is not compiled, nor is what only it declares.
export function productionFiles(files, read) {
  const tracked = new Set(files);
  const queue = [];
  for (const manifest of files.filter((f) => posix.basename(f) === 'Cargo.toml')) {
    const text = read(manifest) ?? '';
    if (!/^\s*\[package\]/m.test(text)) continue;
    for (const f of crateRoots(posix.dirname(manifest), text, files)) queue.push({ file: f, loaded: 'root' });
  }
  const reached = new Set();
  const seen = new Set();
  while (queue.length > 0) {
    const { file, loaded } = queue.pop();
    const key = `${loaded} ${file}`;
    if (seen.has(key) || !tracked.has(file)) continue;
    seen.add(key);
    const text = read(file);
    if (text === null || fileGatedOnTest(text)) continue;
    reached.add(file);
    for (const item of moduleItems(text)) {
      if (!item.test) queue.push(...declaredFiles(file, loaded, item));
    }
  }
  return reached;
}
