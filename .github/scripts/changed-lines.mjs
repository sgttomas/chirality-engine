// Changed product lines of a commit pair (DEL-01-02's Ontology): added or
// modified lines in files whose home is a Module of the product structure,
// without test code. Shared by changed-line coverage and diff-scoped mutation.

import path from 'node:path';
import { STRUCTURE_PATH, homesOf, parseStructure } from './product-structure.mjs';
import { changedFiles, git, mergeBase, resolveCommit, showFile } from './git-diff.mjs';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';

const RUST_MODULES = new Set(['MOD-01', 'MOD-02', 'MOD-03', 'MOD-04']);
const UI_MODULE = 'MOD-05';
const UI_CODE = /\.(?:ts|tsx|js|jsx|mjs|cjs)$/;
// Type declarations only: held by bindings zero-drift and the typecheck.
const UI_DECLARATIONS = ['packages/ui/src/engine/bindings/', 'packages/ui/src/engine/types.ts'];

export function isRustTestFile(file) {
  const base = path.posix.basename(file);
  return base === 'tests.rs' || base.endsWith('_tests.rs');
}

const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*)?test\b[^\]]*\]/g;

function lineAt(text, index) {
  let n = 1;
  for (let i = 0; i < index; i += 1) if (text.charCodeAt(i) === 10) n += 1;
  return n;
}

// The items a `#[cfg(test)]` attribute gates in one Rust source: inline
// items as line ranges, and `mod name;` declarations as module files.
export function cfgTestItems(source) {
  const code = stripRustCommentsAndStrings(source);
  const ranges = [];
  const modules = [];
  for (const m of code.matchAll(CFG_TEST)) {
    let i = m.index + m[0].length;
    // Further attributes on the same item.
    for (;;) {
      while (/\s/.test(code[i] ?? '')) i += 1;
      if (code[i] !== '#') break;
      const close = code.indexOf(']', i);
      if (close === -1) break;
      i = close + 1;
    }
    const semi = code.indexOf(';', i);
    const brace = code.indexOf('{', i);
    if (semi !== -1 && (brace === -1 || semi < brace)) {
      const decl = /^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*$/.exec(code.slice(i, semi).trim());
      // Stripping keeps lines, not offsets: `#[path = "..."]` is read from the source's lines.
      const raw = source.split('\n').slice(lineAt(code, m.index) - 1, lineAt(code, semi)).join('\n');
      const pathAttr = /#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]/.exec(raw)?.[1] ?? null;
      if (decl) modules.push({ name: decl[1], path: pathAttr });
      continue;
    }
    if (brace === -1) continue;
    let depth = 0;
    let end = brace;
    for (; end < code.length; end += 1) {
      if (code[end] === '{') depth += 1;
      else if (code[end] === '}' && (depth -= 1) === 0) break;
    }
    ranges.push([lineAt(code, m.index), lineAt(code, end)]);
  }
  return { ranges, modules };
}

// The file a `mod name;` in `file` names.
function moduleFiles(file, decl) {
  const dir = path.posix.dirname(file);
  if (decl.path) return [path.posix.normalize(path.posix.join(dir, decl.path))];
  const base = path.posix.basename(file, '.rs');
  const owner = ['lib', 'main', 'mod'].includes(base) ? dir : path.posix.join(dir, base);
  return [path.posix.join(owner, `${decl.name}.rs`), path.posix.join(owner, decl.name, 'mod.rs')];
}

function lsTree(root, rev) {
  return git(root, ['ls-tree', '-r', '-z', '--name-only', rev]).split('\0').filter(Boolean);
}

// Rust files at `rev` that only `#[cfg(test)]` code reaches, and what lies under them.
export function rustTestOnlyFiles(root, rev, files = lsTree(root, rev)) {
  const testOnly = new Set();
  for (const file of files.filter((f) => f.startsWith('crates/') && f.endsWith('.rs'))) {
    const text = showFile(root, rev, file);
    if (text === null || !text.includes('cfg')) continue;
    for (const decl of cfgTestItems(text).modules) {
      for (const target of moduleFiles(file, decl)) testOnly.add(target);
    }
  }
  const prefixes = [...testOnly].map((f) => (f.endsWith('/mod.rs') ? f.slice(0, -'mod.rs'.length) : `${f.slice(0, -'.rs'.length)}/`));
  return (file) => testOnly.has(file) || prefixes.some((p) => file.startsWith(p));
}

function moduleOf(structure, file) {
  const homes = homesOf(structure, file);
  return homes.length === 1 && homes[0].module ? homes[0].module : null;
}

// What kind of product file `file` is: 'rust', 'ui', or null when its lines
// are never product lines.
export function productKind(structure, file, rustTestOnly = () => false) {
  const module = moduleOf(structure, file);
  if (!module) return null;
  if (RUST_MODULES.has(module) && file.endsWith('.rs')) {
    return isRustTestFile(file) || rustTestOnly(file) ? null : 'rust';
  }
  if (module === UI_MODULE && UI_CODE.test(file) && !file.endsWith('.d.ts')) {
    return UI_DECLARATIONS.some((d) => file === d || file.startsWith(d)) ? null : 'ui';
  }
  return null;
}

// Resolves a pair as the router does: from the merge base to the head.
export function resolvePair(root, base, head) {
  const headSha = resolveCommit(root, head);
  const baseSha = resolveCommit(root, base);
  return { base: baseSha, head: headSha, mergeBase: mergeBase(root, baseSha, headSha) };
}

// `{ base, head, mergeBase, files: [{ path, kind, module, lines }] }`, files in
// byte order and lines ascending; `kinds` limits it to 'rust' and/or 'ui'.
export function changedProductLines({ root, base, head, kinds = ['rust', 'ui'] }) {
  const pair = resolvePair(root, base, head);
  const structureText = showFile(root, pair.head, STRUCTURE_PATH);
  if (structureText === null) throw new Error(`${STRUCTURE_PATH} is absent at ${pair.head}`);
  const { structure, problems } = parseStructure(structureText);
  if (problems.length > 0) throw new Error(`${STRUCTURE_PATH} does not parse at ${pair.head}: ${problems[0].message}`);
  const changes = changedFiles(root, pair.mergeBase, pair.head).filter((c) => c.status !== 'D' && c.added.length > 0);
  const testOnly = changes.some((c) => c.path.endsWith('.rs')) ? rustTestOnlyFiles(root, pair.head) : () => false;
  const files = [];
  for (const change of changes) {
    const kind = productKind(structure, change.path, testOnly);
    if (!kind || !kinds.includes(kind)) continue;
    let lines = change.added.map((a) => a.line);
    if (kind === 'rust') {
      const { ranges } = cfgTestItems(showFile(root, pair.head, change.path) ?? '');
      lines = lines.filter((n) => !ranges.some(([from, to]) => n >= from && n <= to));
    }
    if (lines.length > 0) files.push({ path: change.path, kind, module: moduleOf(structure, change.path), lines: [...new Set(lines)].sort((a, b) => a - b) });
  }
  files.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return { ...pair, files };
}
