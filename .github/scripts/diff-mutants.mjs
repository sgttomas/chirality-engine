#!/usr/bin/env node
// Diff-scoped mutation testing (DEL-01-02 REQ-005): mutants of the changed
// Rust product lines of a commit pair, each run against the fast tests of its
// crate and every crate that depends on it; a mutant every test survives
// fails the check, named. Uses cargo-mutants in a scratch copy of the tree, so
// tracked files are never changed.
//
//   node .github/scripts/diff-mutants.mjs --base <rev> [--head <rev>] [--root <dir>]
//     [--rust-packages "<pkg> ..."] [--jobs <n>] [--skip-baseline] [--timeout <s>] [--json]
//
// The head must be the checked-out commit: cargo-mutants mutates the tree.

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { changedProductLines } from './changed-lines.mjs';
import { dependents, workspaceAt } from './gate-route.mjs';
import { git, resolveCommit } from './git-diff.mjs';

function readTree(root) {
  return (f) => {
    try {
      return fs.readFileSync(path.join(root, f), 'utf8');
    } catch {
      return null;
    }
  };
}

function listed(dir, name) {
  try {
    return fs.readFileSync(path.join(dir, 'mutants.out', name), 'utf8').split('\n').map((l) => l.trim()).filter(Boolean);
  } catch {
    return [];
  }
}

export function diffMutants({ root = process.cwd(), base, head = 'HEAD', rustPackages = null, jobs = 1, skipBaseline = false, timeout = null }) {
  const checkedOut = resolveCommit(root, 'HEAD');
  const changed = changedProductLines({ root, base, head, kinds: ['rust'] });
  if (changed.head !== checkedOut) throw new Error(`head ${changed.head} is not the checked-out commit ${checkedOut}`);
  const result = { base: changed.base, head: changed.head, mergeBase: changed.mergeBase, files: changed.files.map((f) => `${f.path} (${f.lines.length} lines)`), mutants: null, seconds: 0, ok: true };
  if (changed.files.length === 0) return result;
  const dirty = git(root, ['status', '--porcelain', '--untracked-files=no', '--', ...changed.files.map((f) => f.path)]).trim();
  if (dirty) throw new Error(`the changed files differ from the head in the working tree:\n${dirty}`);

  const workspace = workspaceAt(readTree(root));
  const tested = rustPackages ?? dependents(workspace, workspace.filter((c) => changed.files.some((f) => f.path.startsWith(`${c.dir}/`))).map((c) => c.name));
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-mutants-'));
  try {
    const patch = path.join(tmp, 'changed.diff');
    fs.writeFileSync(patch, git(root, ['diff', '--no-color', '--no-ext-diff', '--no-textconv', '--src-prefix=a/', '--dst-prefix=b/', changed.mergeBase, changed.head, '--', ...changed.files.map((f) => f.path)]));
    const args = ['mutants', '--in-diff', patch, '--output', tmp, '--no-shuffle', '--jobs', String(jobs), '--colors', 'never', '--cargo-arg=--locked'];
    for (const p of tested) args.push('--test-package', p);
    if (skipBaseline) args.push('--baseline', 'skip');
    if (timeout || skipBaseline) args.push('--timeout', String(timeout ?? 300));
    const started = Date.now();
    const run = spawnSync('cargo', args, { cwd: root, stdio: ['ignore', 2, 'inherit'] });
    result.seconds = Math.round((Date.now() - started) / 100) / 10;
    result.mutants = {
      tested,
      caught: listed(tmp, 'caught.txt').length,
      missed: listed(tmp, 'missed.txt'),
      timeout: listed(tmp, 'timeout.txt').length,
      unviable: listed(tmp, 'unviable.txt').length,
    };
    // 0: every mutant caught; 2: some missed; 3: some timed out, none missed.
    if (run.status === 2 || result.mutants.missed.length > 0) result.ok = false;
    else if (run.status !== 0 && run.status !== 3) throw new Error(`cargo mutants exited ${run.status ?? run.signal}${run.status === 4 ? ' (the tests fail on the unmutated tree)' : ''}`);
    return result;
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

export function renderText(result) {
  const lines = [];
  if (!result.mutants) {
    lines.push('diff-mutants: no changed Rust product lines');
  } else {
    const m = result.mutants;
    lines.push(`diff-mutants: ${result.files.join(', ')}`);
    lines.push(`diff-mutants: ${m.caught} caught, ${m.missed.length} missed, ${m.timeout} timed out, ${m.unviable} unviable in ${result.seconds}s (tests of ${m.tested.join(', ')})`);
    for (const name of m.missed) lines.push(`missed: ${name}`);
  }
  return `${lines.join('\n')}\n`;
}

function main(argv) {
  const opts = { root: process.cwd(), json: false, jobs: 1, skipBaseline: false };
  const keys = { '--base': 'base', '--head': 'head', '--root': 'root', '--rust-packages': 'rustPackages', '--jobs': 'jobs', '--timeout': 'timeout' };
  for (let i = 0; i < argv.length; i += 1) {
    const key = keys[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else if (argv[i] === '--json') {
      opts.json = true;
    } else if (argv[i] === '--skip-baseline') {
      opts.skipBaseline = true;
    } else {
      opts.bad = argv[i];
    }
  }
  if (opts.bad !== undefined || !opts.base) {
    console.error('usage: diff-mutants.mjs --base <rev> [--head <rev>] [--root <dir>] [--rust-packages "<pkg> ..."] [--jobs <n>] [--skip-baseline] [--timeout <s>] [--json]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  if (typeof opts.rustPackages === 'string') opts.rustPackages = opts.rustPackages.split(/[\s,]+/).filter(Boolean);
  if (opts.rustPackages?.length === 0) opts.rustPackages = null;
  let result;
  try {
    result = diffMutants(opts);
  } catch (err) {
    console.error(`diff-mutants: ${String(err.stderr || err.message).trim()}`);
    process.exit(2);
  }
  process.stdout.write(opts.json ? `${JSON.stringify(result, null, 2)}\n` : renderText(result));
  process.exit(result.ok ? 0 : 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
