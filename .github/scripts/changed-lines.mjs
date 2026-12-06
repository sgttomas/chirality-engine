// Changed product lines of a commit pair: added or
// modified lines in files whose home is a Module of the product structure,
// without test code; of a product file moved to one of the same kind, only
// what the move changed. Shared by changed-line coverage and diff-scoped
// mutation.

import path from 'node:path';
import { STRUCTURE_PATH, homesOf, parseStructure } from './product-structure.mjs';
import { changedFiles, git, mergeBase, renames, resolveCommit, showFile } from './git-diff.mjs';
import { cfgTestItems, declaredFiles, moduleItems, productionFiles } from './rust-modules.mjs';
import { stripRustCommentsAndStrings } from './rust-paths.mjs';

export { cfgTestItems };

const UI_MODULE = 'MOD-05';
const UI_CODE = /\.(?:ts|tsx|js|jsx|mjs|cjs)$/;
// Type declarations only: held by bindings zero-drift and the typecheck.
const UI_DECLARATIONS = ['packages/ui/src/engine/bindings/', 'packages/ui/src/engine/types.ts'];

export function isRustTestFile(file) {
  const base = path.posix.basename(file);
  return base === 'tests.rs' || base.endsWith('_tests.rs');
}

function lsTree(root, rev) {
  return git(root, ['ls-tree', '-r', '-z', '--name-only', rev]).split('\0').filter(Boolean);
}

// Outside tests (`crates/*/tests/` and the like) are never product code and
// say nothing about which product files are test-only.
const OUTSIDE_TESTS = /^crates\/[^/]+\/(?:tests|benches|examples)\//;

// The Rust files at `rev` a production target compiles, and a test of
// whether a file is one only `#[cfg(test)]` code reaches: through a gated
// declaration, any declaration of a file so reached, or a directory under
// one. A file a production target compiles never is.
function rustFileClasses(root, rev, files = lsTree(root, rev)) {
  const texts = new Map();
  const read = (f) => {
    if (!texts.has(f)) texts.set(f, showFile(root, rev, f));
    return texts.get(f);
  };
  const production = productionFiles(files, read);
  const queue = [];
  for (const file of files.filter((f) => f.startsWith('crates/') && f.endsWith('.rs') && !OUTSIDE_TESTS.test(f))) {
    const text = read(file);
    if (text === null || !text.includes('cfg')) continue;
    const loaded = /^crates\/[^/]+\/src\/(?:lib|main|bin\/[^/]+)\.rs$/.test(file) ? 'root' : 'module';
    for (const item of moduleItems(text)) {
      if (item.test && item.kind !== 'inline') queue.push(...declaredFiles(file, loaded, item));
    }
  }
  const testOnly = new Set();
  const seen = new Set();
  while (queue.length > 0) {
    const { file, loaded } = queue.pop();
    if (seen.has(`${loaded} ${file}`)) continue;
    seen.add(`${loaded} ${file}`);
    testOnly.add(file);
    const text = read(file);
    if (text !== null) for (const item of moduleItems(text)) queue.push(...declaredFiles(file, loaded, item));
  }
  const prefixes = [...testOnly].map((f) => (f.endsWith('/mod.rs') ? f.slice(0, -'mod.rs'.length) : `${f.slice(0, -'.rs'.length)}/`));
  return { production, testOnly: (file) => !production.has(file) && (testOnly.has(file) || prefixes.some((p) => file.startsWith(p))) };
}

export function rustTestOnlyFiles(root, rev, files) {
  return rustFileClasses(root, rev, files).testOnly;
}

// The Modules whose Locations name a crate or the `crates` root: every one
// but the interface package's. External Modules have no Locations and so are
// never here.
const namesCrates = (token) => token === 'crates' || token.startsWith('crates/');
export function rustModules(structure) {
  return new Set(structure.modules.filter((m) => m.id && m.id !== UI_MODULE && m.includes.some(namesCrates)).map((m) => m.id));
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
  if (rustModules(structure).has(module) && file.endsWith('.rs')) {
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

// Inner `#![cfg(...)]` attributes that gate a whole file on `test`.
const FILE_CFG_TEST = /#\s*!\s*\[\s*cfg\s*\(([^\]]*)\]/g;
function fileGatedOnTest(text) {
  const code = stripRustCommentsAndStrings(text);
  return [...code.matchAll(FILE_CFG_TEST)].some((m) => /\btest\b/.test(m[1].replace(/not\s*\(\s*test\s*\)/g, '')));
}

// Lines of a moved Rust file that were `#[cfg(test)]` code at the source and
// are not now: unchanged lines, mapped through the move's hunks.
function ungatedLines(oldText, newText, move) {
  const inRanges = (ranges) => (n) => ranges.some(([a, b]) => n >= a && n <= b);
  const wasTest = inRanges(cfgTestItems(oldText).ranges);
  const isTest = inRanges(cfgTestItems(newText).ranges);
  const removed = new Set(move.removed.map((r) => r.line));
  const added = new Set(move.added.map((a) => a.line));
  const out = [];
  const oldCount = oldText.split('\n').length;
  for (let o = 1, n = 1; o <= oldCount; o += 1) {
    if (removed.has(o)) continue;
    while (added.has(n)) n += 1;
    if (wasTest(o) && !isTest(n)) out.push({ line: n });
    n += 1;
  }
  return out;
}

// The lines each added file moved from a product file adds over it, by its
// head path: those of a file git pairs with one deleted (at RENAME_SIMILARITY
// or more) that was, at the merge base, a product file of the kind it now
// is, and for Rust one a production target compiled and not gated on `test`
// as a whole. A Rust move also counts lines it takes out of `#[cfg(test)]`
// items. Any other source (an outside, test, test-only or uncompiled file,
// another kind, or a merge base whose structure does not parse), a change
// holding a NUL byte, a copy, the unpaired part of a split and a rewrite
// below the threshold leave every line added.
function movedProductLines(root, pair, changes, kindAtHead) {
  const added = new Set(changes.filter((c) => c.status === 'A' && kindAtHead(c.path)).map((c) => c.path));
  const deleted = new Set(changes.filter((c) => c.status === 'D').map((c) => c.path));
  if (added.size === 0 || deleted.size === 0) return new Map();
  const moves = renames(root, pair.mergeBase, pair.head).filter((r) => added.has(r.path) && deleted.has(r.from) && !r.binary);
  if (moves.length === 0) return new Map();
  const text = showFile(root, pair.mergeBase, STRUCTURE_PATH);
  const parsed = text === null ? null : parseStructure(text);
  if (!parsed || parsed.problems.length > 0) return new Map();
  const rust = moves.some((r) => r.from.endsWith('.rs')) ? rustFileClasses(root, pair.mergeBase) : { production: new Set(), testOnly: () => false };
  const out = new Map();
  for (const move of moves) {
    const kind = kindAtHead(move.path);
    if (productKind(parsed.structure, move.from, rust.testOnly) !== kind) continue;
    if (kind !== 'rust') {
      out.set(move.path, move);
      continue;
    }
    const oldText = showFile(root, pair.mergeBase, move.from) ?? '';
    if (!rust.production.has(move.from) || fileGatedOnTest(oldText)) continue;
    out.set(move.path, { ...move, added: [...move.added, ...ungatedLines(oldText, showFile(root, pair.head, move.path) ?? '', move)] });
  }
  return out;
}

// `{ base, head, mergeBase, files: [{ path, kind, module, lines, from? }] }`,
// files in byte order and lines ascending; `from` names the product file a
// moved file came from. `kinds` limits it to 'rust' and/or 'ui'.
export function changedProductLines({ root, base, head, kinds = ['rust', 'ui'] }) {
  const pair = resolvePair(root, base, head);
  const structureText = showFile(root, pair.head, STRUCTURE_PATH);
  if (structureText === null) throw new Error(`${STRUCTURE_PATH} is absent at ${pair.head}`);
  const { structure, problems } = parseStructure(structureText);
  if (problems.length > 0) throw new Error(`${STRUCTURE_PATH} does not parse at ${pair.head}: ${problems[0].message}`);
  const all = changedFiles(root, pair.mergeBase, pair.head);
  const testOnly = all.some((c) => c.status !== 'D' && c.path.endsWith('.rs')) ? rustTestOnlyFiles(root, pair.head) : () => false;
  const kindAtHead = (file) => {
    const kind = productKind(structure, file, testOnly);
    return kind && kinds.includes(kind) ? kind : null;
  };
  const moved = movedProductLines(root, pair, all, kindAtHead);
  const files = [];
  for (const change of all.filter((c) => c.status !== 'D')) {
    const kind = kindAtHead(change.path);
    if (!kind) continue;
    const move = moved.get(change.path);
    let lines = (move ? move.added : change.added).map((a) => a.line);
    if (lines.length > 0 && kind === 'rust') {
      const { ranges } = cfgTestItems(showFile(root, pair.head, change.path) ?? '');
      lines = lines.filter((n) => !ranges.some(([from, to]) => n >= from && n <= to));
    }
    if (lines.length > 0) files.push({ path: change.path, kind, module: moduleOf(structure, change.path), lines: [...new Set(lines)].sort((a, b) => a - b), ...(move ? { from: move.from } : {}) });
  }
  files.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return { ...pair, files };
}
