#!/usr/bin/env node
// Diff-scoped mutation testing: mutants of the changed Rust product lines of a
// commit pair, a crate at a time, in two stages. Each mutant runs first
// against the fast tests of its own crate; only the ones those tests miss run
// again, by name, against the crates that depend on it. A mutant every test
// survives fails the check, named. Uses cargo-mutants in a scratch copy of the
// tree, so tracked files are never changed. `--rust-packages` runs every
// mutant once against the packages it names instead.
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

const OUTCOMES = ['caught', 'missed', 'timeout', 'unviable'];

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

// A regular expression matching exactly the mutant named `name`, in the
// syntax cargo-mutants reads.
export const exactName = (name) => `^${name.replace(/[\\.+*?()|[\]{}^$#&\-~]/g, '\\$&')}$`;

// The runs a change needs: `[{ crate, files, own, dependents }]`, one per
// crate holding a changed file, in member order. `own` tests every mutant of
// `files`; `dependents` tests those `own` misses. Explicit `rustPackages` make
// one run of every file against them.
export function mutationPlan(workspace, files, rustPackages = null) {
  if (rustPackages) return [{ crate: null, files, own: rustPackages, dependents: [] }];
  const ownerOf = (f) => workspace.find((c) => f.startsWith(`${c.dir}/`))?.name ?? null;
  const plan = [];
  for (const crate of [...workspace.map((c) => c.name), null]) {
    const held = files.filter((f) => ownerOf(f) === crate);
    if (held.length === 0) continue;
    const own = crate ? [crate] : [];
    plan.push({ crate, files: held, own, dependents: crate ? dependents(workspace, own).filter((n) => n !== crate) : [] });
  }
  return plan;
}

// One cargo-mutants run: its outcomes by name. Exits 0 (all caught), 2 (some
// missed) and 3 (some timed out, none missed) are verdicts; any other fails.
function runMutants({ root, tmp, label, patch, testPackages, names, jobs, skipBaseline, timeout }) {
  const out = path.join(tmp, label);
  const args = ['mutants', '--in-diff', patch, '--output', out, '--no-shuffle', '--jobs', String(jobs), '--colors', 'never', '--cargo-arg=--locked'];
  for (const p of testPackages) args.push('--test-package', p);
  for (const n of names ?? []) args.push('--re', exactName(n));
  if (skipBaseline) args.push('--baseline', 'skip');
  if (timeout || skipBaseline) args.push('--timeout', String(timeout ?? 300));
  const run = spawnSync('cargo', args, { cwd: root, stdio: ['ignore', 2, 'inherit'] });
  if (run.status !== 0 && run.status !== 2 && run.status !== 3) throw new Error(`cargo mutants exited ${run.status ?? run.signal}${run.status === 4 ? ' (the tests fail on the unmutated tree)' : ''}`);
  return Object.fromEntries(OUTCOMES.map((o) => [o, listed(out, `${o}.txt`)]));
}

export function diffMutants({ root = process.cwd(), base, head = 'HEAD', rustPackages = null, jobs = 1, skipBaseline = false, timeout = null }) {
  const checkedOut = resolveCommit(root, 'HEAD');
  const changed = changedProductLines({ root, base, head, kinds: ['rust'] });
  if (changed.head !== checkedOut) throw new Error(`head ${changed.head} is not the checked-out commit ${checkedOut}`);
  const result = { base: changed.base, head: changed.head, mergeBase: changed.mergeBase, files: changed.files.map((f) => `${f.path} (${f.lines.length} lines)`), mutants: null, seconds: 0, ok: true };
  if (changed.files.length === 0) return result;
  const dirty = git(root, ['status', '--porcelain', '--untracked-files=no', '--', ...changed.files.map((f) => f.path)]).trim();
  if (dirty) throw new Error(`the changed files differ from the head in the working tree:\n${dirty}`);

  const plan = mutationPlan(workspaceAt(readTree(root)), changed.files.map((f) => f.path), rustPackages);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-mutants-'));
  const started = Date.now();
  try {
    const m = { tested: [], caught: 0, missed: [], timeout: 0, unviable: 0, crates: [] };
    plan.forEach((step, i) => {
      const patch = path.join(tmp, `changed-${i}.diff`);
      fs.writeFileSync(patch, git(root, ['diff', '--no-color', '--no-ext-diff', '--no-textconv', '--src-prefix=a/', '--dst-prefix=b/', changed.mergeBase, changed.head, '--', ...step.files]));
      const opts = { root, tmp, patch, jobs, skipBaseline, timeout };
      const own = runMutants({ ...opts, label: `own-${i}`, testPackages: step.own });
      const record = { crate: step.crate, own: step.own, dependents: step.dependents, ownMissed: own.missed.length, dependentsKilled: 0 };
      let missed = own.missed;
      const later = { caught: [], timeout: [], unviable: [] };
      if (missed.length > 0 && step.dependents.length > 0) {
        const again = runMutants({ ...opts, label: `dependents-${i}`, testPackages: step.dependents, names: missed });
        const survivors = new Set(missed);
        const seen = new Set(OUTCOMES.flatMap((o) => again[o]));
        const unexamined = missed.filter((n) => !seen.has(n));
        if (unexamined.length > 0) throw new Error(`the dependents' run did not examine: ${unexamined.join('; ')}`);
        for (const o of Object.keys(later)) later[o] = again[o].filter((n) => survivors.has(n));
        missed = again.missed.filter((n) => survivors.has(n));
        record.dependentsKilled = later.caught.length + later.timeout.length + later.unviable.length;
      }
      m.caught += own.caught.length + later.caught.length;
      m.timeout += own.timeout.length + later.timeout.length;
      m.unviable += own.unviable.length + later.unviable.length;
      m.missed.push(...missed);
      for (const p of [...step.own, ...(own.missed.length > 0 ? step.dependents : [])]) if (!m.tested.includes(p)) m.tested.push(p);
      m.crates.push(record);
    });
    result.mutants = m;
    result.ok = m.missed.length === 0;
    return result;
  } finally {
    result.seconds = Math.round((Date.now() - started) / 100) / 10;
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
    for (const c of m.crates) {
      if (c.ownMissed > 0 && c.dependents.length > 0) lines.push(`  ${c.crate}: ${c.ownMissed} survived its own tests; ${c.dependentsKilled} of them killed by the tests of ${c.dependents.join(', ')}`);
    }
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
