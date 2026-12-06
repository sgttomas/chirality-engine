#!/usr/bin/env node
// Rust changed-line coverage measured locally in the order `harness` measures
// it: the route's packages, one instrumented build from a clean workspace, the
// fast tests, the bindings export and the thin path where the route runs them,
// then the report and the changed-line check. Exits with that check's code;
// 2 when a step before it fails.
//
//   node .github/scripts/local-coverage.mjs --base <rev> [--head <rev>] [--root <dir>]
//
// The head must be the checked-out commit, with no tracked file changed: what
// is measured is the working tree. The bindings are exported to a scratch
// directory, so no tracked file is written.

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { classify } from './gate-route.mjs';
import { git, resolveCommit } from './git-diff.mjs';

const SCRIPTS = path.dirname(fileURLToPath(import.meta.url));

class StepFailed extends Error {}

// The environment `cargo llvm-cov show-env` gives, as `eval` in a shell sets
// it, over harness's own job environment.
function coverageEnv(root) {
  const env = { ...process.env, CARGO_TERM_COLOR: 'never', CARGO_INCREMENTAL: '0' };
  const shown = spawnSync('cargo', ['llvm-cov', 'show-env', '--sh'], { cwd: root, env, encoding: 'utf8' });
  if (shown.status !== 0) throw new StepFailed(`cargo llvm-cov show-env exited ${shown.status ?? shown.signal}: ${(shown.stderr ?? '').trim()}`);
  const r = spawnSync('bash', ['-c', 'set -euo pipefail; eval "$1"; node -e "process.stdout.write(JSON.stringify(process.env))"', 'show-env', shown.stdout], { cwd: root, env, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
  if (r.status !== 0) throw new StepFailed(`the environment cargo llvm-cov show-env gives does not evaluate: ${r.stderr.trim()}`);
  return JSON.parse(r.stdout);
}

function step(label, cmd, args, { root, env }) {
  console.error(`local-coverage: ${label}: ${[cmd, ...args].join(' ')}`);
  const r = spawnSync(cmd, args, { cwd: root, env, stdio: 'inherit' });
  return r.status ?? 128;
}

export function localCoverage({ root = process.cwd(), base, head = 'HEAD' }) {
  const route = classify({ root, base, head });
  if (!route.base) throw new StepFailed(`commits ${base} and ${head} cannot both be read`);
  const checkedOut = resolveCommit(root, 'HEAD');
  if (route.head !== checkedOut) throw new StepFailed(`head ${route.head} is not the checked-out commit ${checkedOut}`);
  const dirty = git(root, ['status', '--porcelain', '--untracked-files=no']).trim();
  if (dirty) throw new StepFailed(`tracked files differ from the head:\n${dirty}`);
  if (!route.rust) {
    console.log(`local-coverage: route ${route.route} runs no Rust coverage`);
    return 0;
  }

  const env = coverageEnv(root);
  const opts = { root, env };
  const packages = route.rustPackages.flatMap((p) => ['-p', p]);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'local-coverage-'));
  const must = (label, cmd, args, o = opts) => {
    const status = step(label, cmd, args, o);
    if (status !== 0) throw new StepFailed(`${label} exited ${status}`);
  };
  try {
    must('clean', 'cargo', ['llvm-cov', 'clean', '--workspace']);
    must('Rust tests', 'cargo', ['test', '--locked', '--tests', ...packages]);
    if (route.bindings) {
      must('bindings export', 'cargo', ['test', '--locked', '--tests', ...packages, 'export_bindings'], { root, env: { ...env, TS_RS_EXPORT_DIR: path.join(tmp, 'bindings') } });
    }
    if (route.thinPath !== 'none') {
      must('thin path', process.execPath, [path.join(SCRIPTS, 'thin-path.mjs'), '--stage', route.thinPath, '--rust-packages', route.rustPackages.join(' '), '--root', root, '--output', path.join(tmp, 'thin-path.json')]);
    }
    const lcov = path.join(tmp, 'rust.lcov');
    must('report', 'cargo', ['llvm-cov', 'report', '--lcov', '--output-path', lcov]);
    return step('changed-line coverage', process.execPath, [path.join(SCRIPTS, 'changed-coverage.mjs'), '--base', route.base, '--head', route.head, '--root', root, '--scope', 'rust', '--lcov-rust', lcov], opts);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

function main(argv) {
  const opts = { root: process.cwd() };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--base': 'base', '--head': 'head', '--root': 'root' }[argv[i]];
    if (!key || argv[i + 1] === undefined) {
      console.error('usage: local-coverage.mjs --base <rev> [--head <rev>] [--root <dir>]');
      process.exit(2);
    }
    opts[key] = argv[i + 1];
    i += 1;
  }
  if (!opts.base) {
    console.error('usage: local-coverage.mjs --base <rev> [--head <rev>] [--root <dir>]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  try {
    process.exit(localCoverage(opts));
  } catch (err) {
    if (!(err instanceof StepFailed)) throw err;
    console.error(`local-coverage: ${err.message}`);
    process.exit(2);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
