#!/usr/bin/env node
// Advisory changed-line coverage. Gaps are reported on stdout.
// An unsuccessful measurement exits 2.
// Rust is measured with cargo-llvm-cov, the interface with @vitest/coverage-v8.
//
//   node .github/scripts/changed-coverage.mjs --base <rev> --head <rev> [--root <dir>]
//     [--scope rust|ui|all] [--rust-packages "<pkg> ..."] [--lcov-rust <file>] [--lcov-ui <file>] [--json]
//
// The caller supplies LCOV for the requested head or the tool measures
// that checkout directly. Only lines listed in the report are counted.

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { git, resolveCommit } from './git-diff.mjs';
import { changedProductLines } from './changed-lines.mjs';
import { dependents, workspaceAt } from './gate-route.mjs';

const UI_DIR = 'packages/ui';

function real(p) {
  try {
    return fs.realpathSync(p);
  } catch {
    return path.resolve(p);
  }
}

// `Map<repository path, Map<line, count>>` from LCOV whose `SF:` paths are
// absolute or relative to `baseDir`; records of one file are merged.
export function parseLcov(text, baseDir, root) {
  const repo = real(root);
  const files = new Map();
  let current = null;
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (line.startsWith('SF:')) {
      if (current || !line.slice(3).trim()) throw new Error('invalid LCOV source record');
      const rel = path.relative(repo, real(path.resolve(baseDir, line.slice(3)))).split(path.sep).join('/');
      current = files.get(rel) ?? new Map();
      files.set(rel, current);
    } else if (line.startsWith('DA:')) {
      if (!current || !/^DA:[1-9]\d*,\d+(?:,.*)?$/.test(line)) throw new Error('invalid LCOV line count');
      const [n, count] = line.slice(3).split(',');
      const at = Number(n);
      current.set(at, Math.max(current.get(at) ?? 0, Number(count)));
    } else if (line === 'end_of_record') {
      current = null;
    }
  }
  if (current || !files.size) throw new Error('empty or incomplete LCOV report');
  return files;
}

// Per changed file: its executable changed lines and those no test executed.
export function assess(changed, coverage) {
  return changed.map((f) => {
    const lines = coverage.get(f.path);
    const executable = lines ? f.lines.filter((n) => lines.has(n)) : [];
    return { path: f.path, kind: f.kind, changed: f.lines.length, measured: Boolean(lines), executable: executable.length, uncovered: executable.filter((n) => lines.get(n) === 0) };
  });
}

function run(cmd, args, cwd, env = {}) {
  execFileSync(cmd, args, { cwd, stdio: ['ignore', 2, 'inherit'], env: { ...process.env, ...env } });
}

function rustLcov(root, packages, dir) {
  const out = path.join(dir, 'rust.lcov');
  run('cargo', ['llvm-cov', '--locked', '--lcov', '--output-path', out, ...packages.flatMap((p) => ['-p', p])], root);
  return out;
}

function uiLcov(root, files, dir) {
  const ui = path.join(root, UI_DIR);
  const vitest = path.join(ui, 'node_modules', '.bin', 'vitest');
  if (!fs.existsSync(vitest)) throw new Error(`${UI_DIR}: vitest is not installed (npm ci)`);
  const include = files.map((f) => `--coverage.include=${path.posix.relative(UI_DIR, f)}`);
  run(vitest, ['run', '--coverage.enabled=true', '--coverage.provider=v8', '--coverage.reporter=lcov', `--coverage.reportsDirectory=${dir}`, ...include], ui);
  return path.join(dir, 'lcov.info');
}

// The packages a Rust change's coverage is measured with: each changed
// crate and every crate that depends on it.
function packagesFor(root, files, head) {
  const workspace = workspaceAt(root, head);
  const seeds = workspace.filter((c) => files.some((f) => f.path.startsWith(`${c.dir}/`))).map((c) => c.name);
  return dependents(workspace, seeds);
}

export function requireCleanHead(root, head) {
  const checkedOut = resolveCommit(root, 'HEAD');
  if (head !== checkedOut) throw new Error(`head ${head} is not the checked-out commit ${checkedOut}`);
  // Lowercase marks assume-unchanged and S marks skip-worktree.
  const hidden = git(root, ['ls-files', '-v', '-z']).split('\0').find((entry) => /^[a-zS] /.test(entry));
  if (hidden) throw new Error(`cannot verify tracked file: ${hidden.slice(2)} (assume-unchanged or skip-worktree)`);
  const dirty = git(root, ['status', '--porcelain', '--untracked-files=no']).trim();
  if (dirty) throw new Error(`tracked files differ from the head:\n${dirty}`);
}

export function changedCoverage({ root = process.cwd(), base, head, scope = 'all', rustPackages = null, lcovRust = null, lcovUi = null }) {
  const kinds = scope === 'all' ? ['rust', 'ui'] : [scope];
  const changed = changedProductLines({ root, base, head, kinds });
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'changed-coverage-'));
  try {
    const results = [];
    for (const kind of kinds) {
      const files = changed.files.filter((f) => f.kind === kind);
      if (files.length === 0) continue;
      let lcov = kind === 'rust' ? lcovRust : lcovUi;
      if (!lcov) {
        requireCleanHead(root, changed.head);
        lcov = kind === 'rust' ? rustLcov(root, rustPackages ?? packagesFor(root, files, changed.head), tmp) : uiLcov(root, files.map((f) => f.path), tmp);
        requireCleanHead(root, changed.head);
      }
      const baseDir = kind === 'rust' ? root : path.join(root, UI_DIR);
      results.push(...assess(files, parseLcov(fs.readFileSync(lcov, 'utf8'), baseDir, root)));
    }
    return { base: changed.base, head: changed.head, mergeBase: changed.mergeBase, scope, files: results, ok: results.every((r) => r.uncovered.length === 0) };
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

export function renderText(result) {
  const lines = [];
  for (const kind of ['rust', 'ui']) {
    const files = result.files.filter((f) => f.kind === kind);
    if (files.length === 0) continue;
    const changed = files.reduce((n, f) => n + f.changed, 0);
    const executable = files.reduce((n, f) => n + f.executable, 0);
    const uncovered = files.reduce((n, f) => n + f.uncovered.length, 0);
    lines.push(`changed-coverage ${kind}: ${changed} changed product lines in ${files.length} files, ${executable} executable, ${uncovered} not executed by any test`);
    for (const f of files.filter((x) => !x.measured)) lines.push(`  no coverage record: ${f.path}`);
  }
  if (result.files.length === 0) lines.push(`changed-coverage: no changed product lines (${result.scope})`);
  for (const f of result.files) for (const n of f.uncovered) lines.push(`uncovered: ${f.path}:${n}`);
  return `${lines.join('\n')}\n`;
}

function main(argv) {
  const opts = { root: process.cwd(), scope: 'all', json: false };
  const keys = { '--base': 'base', '--head': 'head', '--root': 'root', '--scope': 'scope', '--rust-packages': 'rustPackages', '--lcov-rust': 'lcovRust', '--lcov-ui': 'lcovUi' };
  for (let i = 0; i < argv.length; i += 1) {
    const key = keys[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else if (argv[i] === '--json') {
      opts.json = true;
    } else {
      opts.bad = argv[i];
    }
  }
  if (opts.bad !== undefined || !opts.base || !opts.head || !['rust', 'ui', 'all'].includes(opts.scope)) {
    console.error('usage: changed-coverage.mjs --base <rev> --head <rev> [--root <dir>] [--scope rust|ui|all] [--rust-packages "<pkg> ..."] [--lcov-rust <file>] [--lcov-ui <file>] [--json]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  for (const k of ['lcovRust', 'lcovUi']) if (opts[k]) opts[k] = path.resolve(opts[k]);
  if (typeof opts.rustPackages === 'string') opts.rustPackages = opts.rustPackages.split(/[\s,]+/).filter(Boolean);
  if (opts.rustPackages?.length === 0) opts.rustPackages = null;
  let result;
  try {
    result = changedCoverage(opts);
  } catch (err) {
    console.error(`changed-coverage: ${String(err.stderr || err.message).trim()}`);
    process.exit(2);
  }
  process.stdout.write(opts.json ? `${JSON.stringify(result, null, 2)}\n` : renderText(result));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
