#!/usr/bin/env node
// Gate-attack regression suite: applies each attack its
// Ontology lists to a scratch copy of the head commit and runs the real gate
// step from that copy, on an unattacked change (which must pass) and on the
// attacked one (which must be caught, with its rule in the reason).
//
//   node .github/scripts/gate-attacks.mjs [--root <dir>] [--work <dir>] [--case <n>[,<n>...]] [--json] [--verdicts-only]
//
// Exits 0 when every selected case holds, 1 when one does not, 2 on a usage
// or environment error. Offline: Cargo runs with CARGO_NET_OFFLINE and the
// interface uses the root's installed packages/ui/node_modules. Each run
// works in its own `<work>/run-*`, removed when it ends, and nothing else of
// `<work>` but `lock` and `target`, which keeps the Rust build between cases
// and runs. Required cases check the wiring in checks.yml.
// Cases 5 and 6 exercise local review tools only when explicitly selected.
// `--verdicts-only` omits timing for comparison across runs.

import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { CASES, applyEdits, editedFiles } from './gate-attack-cases.mjs';
import { wired } from './gate-attack-wiring.mjs';

// Commits in a scratch copy have fixed identity and time, so their ids repeat.
const COMMIT_ENV = {
  GIT_AUTHOR_NAME: 'gate-attacks',
  GIT_AUTHOR_EMAIL: 'gate-attacks@example.invalid',
  GIT_COMMITTER_NAME: 'gate-attacks',
  GIT_COMMITTER_EMAIL: 'gate-attacks@example.invalid',
  GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z',
  GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z',
};
// `<work>/target` records the head its build is of and when that build began.
const STAMP = '.gate-attacks-head.json';
const STEP_TIMEOUT_MS = 25 * 60 * 1000;
// Set by a developer's shell or cargo llvm-cov show-env. Each
// would change what the gate's own steps build or measure.
const DROPPED_ENV = new Set([
  'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'RUSTFLAGS', 'RUSTDOCFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'CARGO_ENCODED_RUSTDOCFLAGS',
  'CARGO_BUILD_RUSTFLAGS', 'CARGO_BUILD_TARGET_DIR', 'CARGO_TARGET_DIR', 'CARGO_LLVM_COV', 'THIN_PATH_DATA', 'THIN_PATH_OUTPUT',
]);

export class UsageError extends Error {}

// The environment every step of the suite runs with.
export function suiteEnv(env, target) {
  const out = {};
  for (const [k, v] of Object.entries(env)) {
    if (DROPPED_ENV.has(k) || /LLVM_COV|LLVM_PROFILE/.test(k) || k.startsWith('GIT_')) continue;
    out[k] = v;
  }
  return {
    ...out,
    CARGO_TARGET_DIR: target,
    CARGO_NET_OFFLINE: 'true',
    CARGO_TERM_COLOR: 'never',
    npm_config_offline: 'true',
    npm_config_update_notifier: 'false',
    NO_COLOR: '1',
    FORCE_COLOR: '0',
  };
}

function git(dir, args, env = process.env) {
  return execFileSync('git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', '-c', 'core.autocrlf=false', ...args], {
    cwd: dir,
    env: { ...Object.fromEntries(Object.entries(env).filter(([k]) => !k.startsWith('GIT_'))), ...COMMIT_ENV, GIT_CONFIG_NOSYSTEM: '1' },
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    maxBuffer: 64 * 1024 * 1024,
  });
}

function inside(child, parent) {
  const rel = path.relative(parent, child);
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

// A fresh copy of `head` at `copy`: a clone sharing the root's objects, so the
// root's repository is only read. Files no case edits are dated to when the
// kept build of this head began, so Cargo reuses what it built from them and
// rebuilds what it built for another head; edited files keep the copy's time.
export function makeCopy({ root, head, copy, target, edited }) {
  const stampFile = path.join(target, STAMP);
  let stamp = null;
  try {
    stamp = JSON.parse(fs.readFileSync(stampFile, 'utf8'));
  } catch {
    // No build kept yet.
  }
  if (stamp?.head !== head || !Number.isInteger(stamp.since) || stamp.since * 1000 > Date.now()) {
    // After every build kept so far began, and before any of this head's.
    stamp = { head, since: Math.floor(Date.now() / 1000) + 1 };
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, Math.max(0, stamp.since * 1000 - Date.now() + 10));
    fs.mkdirSync(target, { recursive: true });
    fs.writeFileSync(stampFile, `${JSON.stringify(stamp)}\n`);
  }
  fs.rmSync(copy, { recursive: true, force: true });
  git(path.dirname(copy), ['clone', '--quiet', '--shared', '--no-checkout', root, copy]);
  git(copy, ['checkout', '--quiet', '--detach', head]);
  const since = new Date(stamp.since * 1000);
  const skip = new Set(edited);
  for (const file of git(copy, ['ls-files', '-z']).split('\0').filter(Boolean)) {
    if (skip.has(file)) continue;
    const abs = path.join(copy, file);
    if (fs.lstatSync(abs, { throwIfNoEntry: false })?.isFile()) fs.utimesSync(abs, since, since);
  }
}

function linkUi(root, copy) {
  const from = path.join(root, 'packages', 'ui', 'node_modules');
  fs.symlinkSync(from, path.join(copy, 'packages', 'ui', 'node_modules'), 'dir');
}

// Checks out `base` and commits `edits` on it; returns the commit, or `base`
// when there are none.
function commitEdits(copy, base, edits, message) {
  git(copy, ['checkout', '--quiet', '--force', '--detach', base]);
  if (!edits || edits.length === 0) return base;
  applyEdits(
    edits,
    (f) => fs.existsSync(path.join(copy, f)) ? fs.readFileSync(path.join(copy, f), 'utf8') : null,
    (f, text) => fs.writeFileSync(path.join(copy, f), text),
  );
  git(copy, ['add', '-A', '--', ...new Set(edits.map((e) => e.file))]);
  git(copy, ['commit', '--quiet', '-m', message]);
  return git(copy, ['rev-parse', 'HEAD']).trim();
}

// Runs `spec`; a step that writes a JSON report (`spec.report`) is read
// from it, and the report removed.
function runStep(copy, spec, env) {
  const ui = path.join(copy, 'packages', 'ui');
  const [file, args, cwd] = spec.cmd === 'npm' ? ['npm', spec.args, ui] : [process.execPath, [spec.script, ...spec.args], copy];
  const started = Date.now();
  if (spec.report) fs.rmSync(spec.report, { force: true });
  const r = spawnSync(file, args, { cwd, env, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, timeout: STEP_TIMEOUT_MS });
  let report = null;
  if (spec.report) {
    try {
      report = JSON.parse(fs.readFileSync(spec.report, 'utf8'));
    } catch {
      // No report: the step did not get as far as writing one.
    }
    fs.rmSync(spec.report, { force: true });
  }
  return { status: r.status, out: `${r.stdout ?? ''}\n${r.stderr ?? ''}`, report, seconds: (Date.now() - started) / 1000, error: r.error?.message ?? null };
}

const tail = (text, n = 20) => text.trim().split('\n').slice(-n).join('\n');

// Runs one control on its unattacked and attacked commits, when checks.yml
// at the head still runs its step.
function runControl({ copy, tmp, head, env, control, caseId, log }) {
  const workflow = fs.readFileSync(path.join(copy, '.github', 'workflows', 'checks.yml'), 'utf8');
  const out = { step: control.step, script: control.script, wired: null, unattacked: null, attacked: null, seconds: 0 };
  if (!localCase(caseId)) {
    const w = wired(workflow, control.step, control.wiring);
    out.wired = { ok: w.ok, evidence: w.ok ? w.evidence : w.reason };
    log(`case ${caseId} ${control.step} wiring: ${w.ok ? 'held' : `NOT HELD (${w.reason})`}`);
    if (!w.ok) return out;
  }
  for (const side of ['unattacked', 'attacked']) {
    const commit = commitEdits(copy, head, control[side], `gate-attacks: case ${caseId} ${control.step} ${side}`);
    const r = runStep(copy, control.run({ base: head, head: commit, report: path.join(tmp, 'report.json') }), env);
    out.seconds += r.seconds;
    const evidence = side === 'unattacked' ? control.pass(r) : control.caught(r);
    out[side] = { ok: evidence !== null, exit: r.status, evidence, detail: evidence === null ? (r.error ?? tail(r.out)) : null };
    log(`case ${caseId} ${control.step} ${side}: ${evidence === null ? 'NOT HELD' : 'held'} (exit ${r.status}, ${r.seconds.toFixed(1)}s)`);
  }
  return out;
}

// Runs `kase` in `run`, a directory this run owns.
export function runCase({ root, head, run, target, kase, env, log = () => {} }) {
  const copy = path.join(run, 'copy');
  // What the steps leave in the temporary directory goes with the case.
  const tmp = path.join(run, 'tmp');
  const started = Date.now();
  const result = { id: kase.id, attack: kase.attack, ok: false, controls: [], error: null, seconds: 0 };
  try {
    makeCopy({ root, head, copy, target, edited: editedFiles() });
    if (kase.needsUi) linkUi(root, copy);
    fs.rmSync(tmp, { recursive: true, force: true });
    fs.mkdirSync(tmp);
    const caseEnv = { ...env, TMPDIR: tmp };
    for (const control of kase.controls) result.controls.push(runControl({ copy, tmp, head, env: caseEnv, control, caseId: kase.id, log }));
    result.ok = result.controls.every((c) => (localCase(kase.id) || c.wired.ok) && c.unattacked.ok && c.attacked.ok);
  } catch (err) {
    result.error = String(err.stderr || err.message).trim();
  } finally {
    for (const dir of [copy, tmp]) fs.rmSync(dir, { recursive: true, force: true });
    result.seconds = (Date.now() - started) / 1000;
  }
  return result;
}

const have = (cmd, args) => spawnSync(cmd, args, { encoding: 'utf8', stdio: 'ignore' }).status === 0;

// What the selected cases need and the environment lacks.
export function missing(root, cases) {
  const out = [];
  const ids = new Set(cases.map((c) => c.id));
  if (cases.some((c) => c.needsUi) && !fs.existsSync(path.join(root, 'packages', 'ui', 'node_modules', '.bin', 'vitest'))) out.push('packages/ui/node_modules (npm ci in packages/ui)');
  if (cases.length && !have('npm', ['--version'])) out.push('npm');
  if (cases.length && !have('cargo', ['--version'])) out.push('cargo');
  if (ids.has(3) && !have('cargo', ['clippy', '--version'])) out.push('clippy (rustup component add clippy)');
  if (ids.has(5) && !have('cargo', ['llvm-cov', '--version'])) out.push('cargo-llvm-cov 0.9.3 and llvm-tools-preview');
  if (ids.has(6) && !have('cargo', ['mutants', '--version'])) out.push('cargo-mutants 27.1.0');
  return out;
}

// Holds `<work>/lock` for this process; a lock whose process has gone is taken.
function lock(work) {
  const file = path.join(work, 'lock');
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      fs.writeFileSync(file, `${process.pid}\n`, { flag: 'wx' });
      return () => fs.rmSync(file, { force: true });
    } catch (err) {
      if (err.code !== 'EEXIST') throw err;
      const pid = Number(fs.readFileSync(file, 'utf8').trim());
      let alive = false;
      // Not a process id (an empty file reads as 0, which would signal this
      // process's own group): no process holds it.
      if (Number.isInteger(pid) && pid > 0) {
        try {
          process.kill(pid, 0);
          alive = true;
        } catch {
          // Gone.
        }
      }
      if (alive) throw new UsageError(`${work} is in use by process ${pid}`);
      fs.rmSync(file, { force: true });
    }
  }
  throw new UsageError(`cannot lock ${work}`);
}

const localCase = (id) => id === 5 || id === 6;

export function selectCases(spec) {
  if (spec === undefined) return CASES.filter((c) => !localCase(c.id));
  const ids = String(spec).split(',').map((s) => s.trim());
  const picked = ids.map((id) => CASES.find((c) => String(c.id) === id));
  if (ids.length === 0 || picked.some((c) => !c)) throw new UsageError(`--case takes numbers 1 to ${CASES.length}, comma-separated; got ${spec}`);
  return picked;
}

export function runSuite({ root = process.cwd(), work = path.join(os.tmpdir(), 'chirality-gate-attacks'), cases = selectCases(), log = () => {} }) {
  root = path.resolve(root);
  work = path.resolve(work);
  let head;
  try {
    head = git(root, ['rev-parse', '--verify', 'HEAD^{commit}']).trim();
  } catch {
    throw new UsageError(`${root} is not a git repository with a head commit`);
  }
  const top = git(root, ['rev-parse', '--show-toplevel']).trim();
  if (inside(work, fs.realpathSync(top)) || inside(work, top)) throw new UsageError(`--work ${work} is inside the repository; give a directory outside it`);
  const lacking = missing(root, cases);
  if (lacking.length > 0) throw new UsageError(`the suite needs: ${lacking.join('; ')}`);
  fs.mkdirSync(work, { recursive: true });
  const unlock = lock(work);
  const started = Date.now();
  let run = null;
  try {
    run = fs.mkdtempSync(path.join(work, 'run-'));
    const target = path.join(work, 'target');
    const env = suiteEnv(process.env, target);
    const results = cases.map((kase) => runCase({ root, head, run, target, kase, env, log }));
    return { head, ok: results.every((r) => r.ok), cases: results, seconds: (Date.now() - started) / 1000 };
  } finally {
    if (run) fs.rmSync(run, { recursive: true, force: true });
    unlock();
  }
}

const time = (s) => `${s.toFixed(1)}s`;

export function renderText(result, { verdictsOnly = false } = {}) {
  const out = [`gate-attacks: head ${result.head}`];
  for (const c of result.cases) {
    out.push(`case ${c.id} (${c.attack}): ${c.ok ? 'pass' : 'FAIL'}${verdictsOnly ? '' : ` in ${time(c.seconds)}`}`);
    if (c.error) out.push(`  error: ${c.error}`);
    for (const k of c.controls) {
      if (k.wired) out.push(`  ${k.step} (${k.script}): ${k.wired.ok ? 'wired' : 'NOT WIRED'} in checks.yml: ${k.wired.evidence}`);
      if (k.wired && !k.wired.ok) continue;
      const u = k.unattacked;
      const a = k.attacked;
      out.push(`  ${k.step} (${k.script}): unattacked ${u.ok ? 'passes' : 'DOES NOT PASS'} (exit ${u.exit}): ${u.evidence ?? '-'}`);
      out.push(`  ${k.step} (${k.script}): attacked ${a.ok ? 'caught' : 'NOT CAUGHT'} (exit ${a.exit}): ${a.evidence ?? '-'}`);
      if (!verdictsOnly) for (const [side, r] of [['unattacked', u], ['attacked', a]]) if (r.detail) out.push(`    ${side} output:\n${r.detail.replace(/^/gm, '      ')}`);
    }
  }
  const held = result.cases.filter((c) => c.ok).length;
  out.push(`gate-attacks: ${held} of ${result.cases.length} cases pass${verdictsOnly ? '' : ` in ${time(result.seconds)}`}`);
  return `${out.join('\n')}\n`;
}

// The result without times or failure output, for --json --verdicts-only.
export function verdicts(result) {
  return {
    head: result.head,
    ok: result.ok,
    cases: result.cases.map((c) => ({
      id: c.id,
      attack: c.attack,
      ok: c.ok,
      error: c.error,
      controls: c.controls.map((k) => ({
        step: k.step,
        script: k.script,
        wired: k.wired,
        unattacked: k.unattacked && { ok: k.unattacked.ok, exit: k.unattacked.exit, evidence: k.unattacked.evidence },
        attacked: k.attacked && { ok: k.attacked.ok, exit: k.attacked.exit, evidence: k.attacked.evidence },
      })),
    })),
  };
}

const USAGE = 'usage: gate-attacks.mjs [--root <dir>] [--work <dir>] [--case <n>[,<n>...]] [--json] [--verdicts-only]';

function main(argv) {
  const opts = { json: false, verdictsOnly: false };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--root': 'root', '--work': 'work', '--case': 'case' }[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else if (argv[i] === '--json') {
      opts.json = true;
    } else if (argv[i] === '--verdicts-only') {
      opts.verdictsOnly = true;
    } else {
      console.error(`gate-attacks: unknown argument ${argv[i]}\n${USAGE}`);
      process.exit(2);
    }
  }
  let result;
  try {
    result = runSuite({ root: opts.root, work: opts.work, cases: selectCases(opts.case), log: (m) => console.error(`gate-attacks: ${m}`) });
  } catch (err) {
    if (!(err instanceof UsageError)) throw err;
    console.error(`gate-attacks: ${err.message}\n${USAGE}`);
    process.exit(2);
  }
  if (opts.json) process.stdout.write(`${JSON.stringify(opts.verdictsOnly ? verdicts(result) : result, null, 2)}\n`);
  else process.stdout.write(renderText(result, opts));
  process.exit(result.ok ? 0 : 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
