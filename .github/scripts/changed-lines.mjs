// Changed product lines of a commit pair: added or
// modified lines in files whose home is a Module of the product structure,
// without test code; of a product file moved to one of the same kind, only
// what the move changed. Shared by changed-line coverage and diff-scoped
// mutation.

import path from 'node:path';
import { STRUCTURE_PATH, homesOf, parseStructure } from './product-structure.mjs';
import { changedFiles, git, mergeBase, renames, resolveCommit, showFile } from './git-diff.mjs';
import { cfgTestItems, declaredFiles, moduleItems, productionFiles } from './rust-modules.mjs';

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

// Rust files at `rev` that only `#[cfg(test)]` code reaches, and what lies
// under them; a file a production target compiles never is.
export function rustTestOnlyFiles(root, rev, files = lsTree(root, rev)) {
  const texts = new Map();
  const read = (f) => {
    if (!texts.has(f)) texts.set(f, showFile(root, rev, f));
    return texts.get(f);
  };
  const production = productionFiles(files, read);
  const testOnly = new Set();
  for (const file of files.filter((f) => f.startsWith('crates/') && f.endsWith('.rs') && !OUTSIDE_TESTS.test(f))) {
    const text = read(file);
    if (text === null || !text.includes('cfg')) continue;
    const loaded = /^crates\/[^/]+\/src\/(?:lib|main|bin\/[^/]+)\.rs$/.test(file) ? 'root' : 'module';
    for (const item of moduleItems(text)) {
      if (!item.test || item.kind === 'inline') continue;
      for (const target of declaredFiles(file, loaded, item)) testOnly.add(target.file);
    }
  }
  const prefixes = [...testOnly].map((f) => (f.endsWith('/mod.rs') ? f.slice(0, -'mod.rs'.length) : `${f.slice(0, -'.rs'.length)}/`));
  return (file) => !production.has(file) && (testOnly.has(file) || prefixes.some((p) => file.startsWith(p)));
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

// The lines each added file moved from a product file adds over it, by its
// head path: those of a file git pairs with one deleted (at RENAME_SIMILARITY
// or more) that was, at the merge base, a product file of the kind it now
// is. Any other source (an outside, test or test-only file, another kind, or
// a merge base whose structure does not parse) leaves every line added, as
// does a copy, a split or a rewrite git does not pair.
function movedProductLines(root, pair, changes, kindAtHead) {
  const added = new Set(changes.filter((c) => c.status === 'A' && kindAtHead(c.path)).map((c) => c.path));
  const deleted = new Set(changes.filter((c) => c.status === 'D').map((c) => c.path));
  if (added.size === 0 || deleted.size === 0) return new Map();
  const moves = renames(root, pair.mergeBase, pair.head).filter((r) => added.has(r.path) && deleted.has(r.from));
  if (moves.length === 0) return new Map();
  const text = showFile(root, pair.mergeBase, STRUCTURE_PATH);
  const parsed = text === null ? null : parseStructure(text);
  if (!parsed || parsed.problems.length > 0) return new Map();
  const testOnly = moves.some((r) => r.from.endsWith('.rs')) ? rustTestOnlyFiles(root, pair.mergeBase) : () => false;
  return new Map(moves.filter((r) => productKind(parsed.structure, r.from, testOnly) === kindAtHead(r.path)).map((r) => [r.path, r]));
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
