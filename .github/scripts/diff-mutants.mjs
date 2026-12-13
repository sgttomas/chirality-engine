#!/usr/bin/env node
// Diff-scoped mutation testing: mutants of the changed Rust product lines of a
// commit pair, a crate at a time, in two stages. Each mutant runs first
// against the fast tests of its own crate; only the ones those tests miss run
// again, by name, against the crates that depend on it. A mutant every test
// survives fails the check, named. A crate is staged only when each stage
// builds every workspace crate with the features testing them all together
// gives it; otherwise its mutants run once against all of them. Uses cargo-mutants in a
// scratch copy of the tree, so tracked files are never changed.
// `--rust-packages` runs every mutant once against the packages it names.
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
import { featureDifferences, featureSets } from './cargo-features.mjs';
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

// A patch header's path as cargo-mutants 27.1.0 reads every name: quoted,
// with `\\`, `"`, tab and newline escaped, other text as it is, and ended by
// a tab. A name holding another control character is refused, so no file's
// lines can silently go unmutated.
export function patchPath(file) {
  if (/[\0-\x08\x0b-\x1f\x7f]/.test(file)) throw new Error(`${JSON.stringify(file)}: a control character cargo-mutants cannot be given`);
  return `"${file.replace(/[\\"\t\n]/g, (c) => ({ '\\': '\\\\', '"': '\\"', '\t': '\\t', '\n': '\\n' })[c])}"\t`;
}

// A patch that adds exactly the changed product lines of `files` (`{ path,
// lines }`, their text read from the head through `read`), so cargo-mutants
// mutates only code those lines touch: a moved file adds only what the move
// changed, and test code nothing.
export function patchOf(files, read) {
  let out = '';
  for (const f of files) {
    const text = read(f.path);
    if (text === null) throw new Error(`${f.path} cannot be read`);
    const source = text.split('\n');
    out += `--- ${patchPath(`a/${f.path}`)}\n+++ ${patchPath(`b/${f.path}`)}\n`;
    let before = 0;
    for (let i = 0; i < f.lines.length;) {
      let j = i;
      while (j + 1 < f.lines.length && f.lines[j + 1] === f.lines[j] + 1) j += 1;
      const start = f.lines[i];
      const count = j - i + 1;
      out += `@@ -${start - 1 - before},0 +${start},${count} @@\n`;
      for (let n = start; n < start + count; n += 1) out += `+${source[n - 1]}\n`;
      before += count;
      i = j + 1;
    }
  }
  return out;
}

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

// One cargo-mutants run: its outcomes by name. Exits 0 (none missed or timed
// out), 2 (some missed, none timed out) and 3 (some timed out, any missed: in
// 27.1.0 a timeout outranks a miss) are verdicts; any other fails, as does an
// exit its outcome files do not bear out.
function runMutants({ root, tmp, label, patch, crate, testPackages, names, jobs, skipBaseline, timeout }) {
  const out = path.join(tmp, label);
  const args = ['mutants', '--in-diff', patch, '--output', out, '--no-shuffle', '--jobs', String(jobs), '--colors', 'never', '--cargo-arg=--locked'];
  for (const p of testPackages) args.push('--test-package', p);
  for (const n of names ?? []) args.push('--re', exactName(n));
  if (skipBaseline) args.push('--baseline', 'skip');
  if (timeout || skipBaseline) args.push('--timeout', String(timeout ?? 300));
  // 27.1.0 times the mutated crate alone for its baseline, even when the
  // selected tests are a larger suite. Keep a longer automatic limit if set.
  else if (testPackages.length !== 1 || testPackages[0] !== crate) args.push('--minimum-test-timeout', '300');

  // Each worker has a different source tree with the same crate identities.
  // Sharing a build cache can run another mutant's binary as freshly built.
  const env = { ...process.env };
  if (jobs > 1) {
    delete env.CARGO_TARGET_DIR;
    delete env.CARGO_BUILD_TARGET_DIR;
    delete env.CARGO_BUILD_BUILD_DIR;
  }
  const run = spawnSync('cargo', args, { cwd: root, env, stdio: ['ignore', 2, 'inherit'] });
  if (run.status !== 0 && run.status !== 2 && run.status !== 3) throw new Error(`cargo mutants exited ${run.status ?? run.signal}${run.status === 4 ? ' (the tests fail on the unmutated tree)' : ''}`);
  const outcomes = Object.fromEntries(OUTCOMES.map((o) => [o, listed(out, `${o}.txt`)]));
  const [missed, timedOut] = [outcomes.missed.length, outcomes.timeout.length];
  const borne = { 0: missed === 0 && timedOut === 0, 2: missed > 0 && timedOut === 0, 3: timedOut > 0 }[run.status];
  if (!borne) throw new Error(`cargo mutants exited ${run.status} but listed ${missed} missed and ${timedOut} timed out`);
  return outcomes;
}

// Whether `step`'s two stages build each workspace crate with the features
// one run of all its test packages gives it: null when they do, else the
// crates built otherwise.
function stagesDiffer(root, step, names) {
  const whole = featureSets(root, [...step.own, ...step.dependents]);
  const differ = [...featureDifferences(featureSets(root, step.own), whole, names), ...featureDifferences(featureSets(root, step.dependents), whole, names)];
  return differ.length > 0 ? [...new Set(differ)] : null;
}

export function diffMutants({ root = process.cwd(), base, head = 'HEAD', rustPackages = null, jobs = 1, skipBaseline = false, timeout = null }) {
  const checkedOut = resolveCommit(root, 'HEAD');
  const changed = changedProductLines({ root, base, head, kinds: ['rust'] });
  if (changed.head !== checkedOut) throw new Error(`head ${changed.head} is not the checked-out commit ${checkedOut}`);
  const result = { base: changed.base, head: changed.head, mergeBase: changed.mergeBase, files: changed.files.map((f) => `${f.path} (${f.lines.length} lines)`), mutants: null, seconds: 0, ok: true };
  if (changed.files.length === 0) return result;
  const dirty = git(root, ['status', '--porcelain', '--untracked-files=no', '--', ...changed.files.map((f) => f.path)]).trim();
  if (dirty) throw new Error(`the changed files differ from the head in the working tree:\n${dirty}`);

  const workspace = workspaceAt(root, changed.head);
  const plan = mutationPlan(workspace, changed.files.map((f) => f.path), rustPackages);
  const names = new Set(workspace.map((c) => c.name));
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-mutants-'));
  const started = Date.now();
  try {
    const m = { tested: [], caught: 0, missed: [], timeout: 0, unviable: 0, crates: [] };
    plan.forEach((step, i) => {
      const patch = path.join(tmp, `changed-${i}.diff`);
      fs.writeFileSync(patch, patchOf(changed.files.filter((f) => step.files.includes(f.path)), readTree(root)));
      const opts = { root, tmp, patch, crate: step.crate, jobs, skipBaseline, timeout };
      const joint = step.dependents.length > 0 ? stagesDiffer(root, step, names) : null;
      const first = joint ? [...step.own, ...step.dependents] : step.own;
      const own = runMutants({ ...opts, label: `own-${i}`, testPackages: first });
      const record = { crate: step.crate, own: step.own, dependents: step.dependents, joint, ownMissed: own.missed.length, later: { caught: 0, timeout: 0, unviable: 0 } };
      let missed = own.missed;
      const later = { caught: [], timeout: [], unviable: [] };
      if (!joint && missed.length > 0 && step.dependents.length > 0) {
        const again = runMutants({ ...opts, label: `dependents-${i}`, testPackages: step.dependents, names: missed });
        const survivors = new Set(missed);
        const seen = new Set(OUTCOMES.flatMap((o) => again[o]));
        const unexamined = missed.filter((n) => !seen.has(n));
        if (unexamined.length > 0) throw new Error(`the dependents' run did not examine: ${unexamined.join('; ')}`);
        for (const o of Object.keys(later)) later[o] = again[o].filter((n) => survivors.has(n));
        missed = again.missed.filter((n) => survivors.has(n));
        for (const o of Object.keys(later)) record.later[o] = later[o].length;
      }
      m.caught += own.caught.length + later.caught.length;
      m.timeout += own.timeout.length + later.timeout.length;
      m.unviable += own.unviable.length + later.unviable.length;
      m.missed.push(...missed);
      for (const p of [...first, ...(own.missed.length > 0 ? step.dependents : [])]) if (!m.tested.includes(p)) m.tested.push(p);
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
      if (c.joint) lines.push(`  ${c.crate}: tested once with ${c.dependents.join(', ')}, as alone it builds ${c.joint.join(', ')} with other features`);
      else if (c.ownMissed > 0 && c.dependents.length > 0) lines.push(`  ${c.crate}: ${c.ownMissed} survived its own tests; then ${c.later.caught} caught, ${c.later.timeout} timed out, ${c.later.unviable} unviable with ${c.dependents.join(', ')}`);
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
