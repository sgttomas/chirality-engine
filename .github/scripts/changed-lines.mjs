// Changed product lines of a commit pair: added or
// modified lines in files whose home is a Module of the product structure,
// without test code; of a product file moved to one of the same kind, only
// what the move changed. Shared by changed-line coverage and diff-scoped
// mutation.

import path from 'node:path';
import { homesOf } from './product-structure.mjs';
import { changedFiles, mergeBase, renames, resolveCommit, showFile } from './git-diff.mjs';
import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
import { structureAt } from './native-structure.mjs';
import { cfgTestRanges, fileGatedOnTest } from './rust-test-lines.mjs';

export { cfgTestRanges };

const UI_MODULE = 'MOD-05';
const UI_CODE = /\.(?:ts|tsx|js|jsx|mjs|cjs)$/;
// Type declarations only: held by bindings zero-drift and the typecheck.
const UI_DECLARATIONS = ['packages/ui/src/engine/bindings/', 'packages/ui/src/engine/types.ts'];

export function isRustTestFile(file) {
  const base = path.posix.basename(file);
  return base === 'tests.rs' || base.endsWith('_tests.rs');
}

// rustc emits dep-info after module expansion, before the separate Cargo type check.
function targetInputs(dir, build, test, target) {
  const files = new Set();
  const cfg = build.features.flatMap((f) => ['--cfg', 'feature=' + JSON.stringify(f)]);
  if (test) cfg.push('--cfg', 'test');
  if (target) cfg.push('--target', target);
  for (const { source, edition } of build.targets) {
    const output = path.join(dir, '.engine-deps');
    fs.rmSync(output, { force: true });
    // A no_core wrapper lets rustc expand the real module tree without a foreign standard library.
    const input = target ? `#![no_core]\n#[path = ${JSON.stringify(source)}] mod subject;\n` : undefined;
    const result = spawnSync('rustc', [
      '--crate-type=lib', '--crate-name', 'inputs', '--edition', edition, '--emit=dep-info',
      '--error-format=short', ...cfg, target ? '-' : source, '-o', output,
    ], { cwd: dir, input, stdio: ['pipe', 'ignore', 'ignore'], env: { ...process.env, CARGO_MANIFEST_DIR: path.join(dir, build.dir) } });
    if (result.error) throw result.error;
    if (result.signal || !fs.existsSync(output)) return null;
    const listed = fs.readFileSync(output, 'utf8').split('\n').slice(2).filter((l) => l.endsWith('.rs:'))
      .map((l) => path.posix.normalize(l.slice(0, -1).replaceAll('\\ ', ' ')));
    if (!listed.includes(source)) return null;
    for (const file of listed) files.add(file);
  }
  return files;
}

const PLATFORMS = { win32: 'x86_64-pc-windows-msvc', darwin: 'aarch64-apple-darwin', linux: 'x86_64-unknown-linux-gnu' };

// A file used in production on any supported platform wins over a test-only use on this host.
function inputs(dir, build, test, candidates) {
  const files = targetInputs(dir, build, test);
  if (!files) return null;
  for (const [platform, target] of Object.entries(PLATFORMS)) {
    if (candidates.every((file) => files.has(file))) break;
    if (platform === process.platform) continue;
    const other = targetInputs(dir, build, test, target);
    if (!other) return null;
    for (const file of other) files.add(file);
  }
  return files;
}

function classifyFiles(structure, dir, candidates) {
  const production = new Set();
  const tests = new Set();
  for (const { build } of structure.modules) {
    if (build?.kind !== 'crate') continue;
    const files = candidates.filter((f) => f.startsWith(build.dir + '/') && f.endsWith('.rs') &&
      !isRustTestFile(f) && moduleOf(structure, f));
    if (!files.length) continue;
    const normal = inputs(dir, build, false, files);
    if (!normal) continue;
    let test;
    for (const file of files) {
      if (normal.has(file) && !fileGatedOnTest(fs.readFileSync(path.join(dir, file), 'utf8'))) {
        production.add(file);
      } else {
        if (test === undefined) test = inputs(dir, build, true, files);
        if (test?.has(file)) tests.add(file);
      }
    }
  }
  return { production, testOnly: (file) => tests.has(file) };
}

export function rustModules(structure) {
  return new Set(structure.modules.filter((m) => m.build?.kind === 'crate').map((m) => m.id));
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

// Lines of a moved Rust file that were `#[cfg(test)]` code at the source and
// are not now: unchanged lines, mapped through the move's hunks.
function ungatedLines(oldText, newText, move) {
  const inRanges = (ranges) => (n) => ranges.some(([a, b]) => n >= a && n <= b);
  const wasTest = inRanges(cfgTestRanges(oldText));
  const isTest = inRanges(cfgTestRanges(newText));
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
// is, and for Rust one a production target compiled. A Rust move also counts lines it takes out of `#[cfg(test)]`
// items. Any other source (an outside, test, test-only or uncompiled file,
// another kind, or a merge base whose structure cannot be resolved), a change
// holding a NUL byte, a copy, the unpaired part of a split and a rewrite
// below the threshold leave every line added.
function movedProductLines(root, pair, changes, kindAtHead) {
  const added = new Set(changes.filter((c) => c.status === 'A' && kindAtHead(c.path)).map((c) => c.path));
  const deleted = new Set(changes.filter((c) => c.status === 'D').map((c) => c.path));
  if (added.size === 0 || deleted.size === 0) return new Map();
  const moves = renames(root, pair.mergeBase, pair.head).filter((r) => added.has(r.path) && deleted.has(r.from) && !r.binary);
  if (moves.length === 0) return new Map();
  const source = structureAt(root, pair.mergeBase, (s, dir) =>
    [s, classifyFiles(s, dir, moves.map((m) => m.from))], { optional: true });
  if (!source) return new Map();
  const [structure, rust] = source;
  const out = new Map();
  for (const move of moves) {
    const kind = kindAtHead(move.path);
    if (productKind(structure, move.from, rust.testOnly) !== kind) continue;
    if (kind !== 'rust') {
      out.set(move.path, move);
      continue;
    }
    if (!rust.production.has(move.from)) continue;
    const oldText = showFile(root, pair.mergeBase, move.from) ?? '';
    out.set(move.path, { ...move, added: [...move.added, ...ungatedLines(oldText, showFile(root, pair.head, move.path) ?? '', move)] });
  }
  return out;
}

// `{ base, head, mergeBase, files: [{ path, kind, module, lines, from? }] }`,
// files in byte order and lines ascending; `from` names the product file a
// moved file came from. `kinds` limits it to 'rust' and/or 'ui'.
export function changedProductLines({ root, base, head, kinds = ['rust', 'ui'] }) {
  const pair = resolvePair(root, base, head);
  const all = changedFiles(root, pair.mergeBase, pair.head);
  const candidates = kinds.includes('rust') ? all.filter((c) => c.status !== 'D').map((c) => c.path) : [];
  const [structure, { testOnly }] = structureAt(root, pair.head, (s, dir) => [s, classifyFiles(s, dir, candidates)]);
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
      const ranges = cfgTestRanges(showFile(root, pair.head, change.path) ?? '');
      lines = lines.filter((n) => !ranges.some(([from, to]) => n >= from && n <= to));
    }
    if (lines.length > 0) files.push({ path: change.path, kind, module: moduleOf(structure, change.path), lines: [...new Set(lines)].sort((a, b) => a - b), ...(move ? { from: move.from } : {}) });
  }
  files.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return { ...pair, files };
}
