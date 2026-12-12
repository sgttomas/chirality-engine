#!/usr/bin/env node
// Thin-path runner: drives one recorded Codex turn
// through the engine (MOD-02), the Tauri adapter headless (MOD-04) and the
// interface's store (MOD-05), and writes a compact result naming the commit
// and each stage's pass or failure.
//
//   node .github/scripts/thin-path.mjs --stage all|mod05 [--rust-packages "<pkg> ..."] [--root <dir>] [--output <file>]
//
// `all` runs `crates/tauri/tests/thin_path.rs` and hands the data the adapter
// carried to `packages/ui/src/thinPath.test.ts`; `mod05` runs only the
// interface stage, on the engine's committed data, and no Rust. Given the
// packages `harness` tested, the test is built with the same package
// selection (and so the same features), reusing that build.

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { resolveCommit } from './git-diff.mjs';

export const STAGES = ['mod02-engine', 'mod04-tauri', 'mod05-ui'];
const UI_TEST = 'src/thinPath.test.ts';
export const THIN_PATH_CRATE = 'chirality-engine-tauri';

function tail(text, n = 15) {
  return text.trim().split('\n').slice(-n).join('\n');
}

// The cargo arguments of the Rust stages: `packages` selected, the thin path's crate among them.
export function rustArgs(packages = []) {
  const selected = [...new Set([...packages, THIN_PATH_CRATE])];
  return ['test', '--locked', ...selected.flatMap((p) => ['-p', p]), '--test', 'thin_path'];
}

function rustStages(root, dataFile, packages) {
  const run = spawnSync('cargo', rustArgs(packages), {
    cwd: root,
    encoding: 'utf8',
    env: { ...process.env, THIN_PATH_OUTPUT: dataFile },
    maxBuffer: 64 * 1024 * 1024,
  });
  const out = `${run.stdout ?? ''}\n${run.stderr ?? ''}`;
  const evidence = out.match(/^thin-path: EngineClient start_thread via Tauri IPC, estimate\.check_estimate admitted$/m);
  if (evidence) process.stdout.write(`${evidence[0]}\n`);
  return rustVerdict(out, run.status === 0 && fs.existsSync(dataFile) && !!evidence);
}

// The Rust stages from the test's output: each passes once it prints
// `thin-path: <stage> ok`; the first that did not is the broken one (a test
// that does not build or start breaks the first), and later ones did not run.
export function rustVerdict(out, finished) {
  const passed = new Set([...out.matchAll(/^thin-path: (mod0[24]-[a-z]+) ok$/gm)].map((m) => m[1]));
  const stages = {};
  let failed = null;
  for (const stage of STAGES.slice(0, 2)) {
    if (failed) stages[stage] = 'not run';
    else if (passed.has(stage)) stages[stage] = 'pass';
    else {
      failed = stage;
      stages[stage] = 'fail';
    }
  }
  if (!failed && !finished) {
    failed = 'mod04-tauri';
    stages[failed] = 'fail';
  }
  return { stages, failed, detail: failed ? tail(out) : null };
}

// The interface stage on the data in `dataFile`, or on the committed data.
function uiStage(root, dataFile) {
  const ui = path.join(root, 'packages', 'ui');
  const vitest = path.join(ui, 'node_modules', '.bin', 'vitest');
  if (!fs.existsSync(vitest)) return { ok: false, detail: 'packages/ui: vitest is not installed (npm ci)' };
  const env = { ...process.env };
  if (dataFile) env.THIN_PATH_DATA = fs.readFileSync(dataFile, 'utf8');
  else delete env.THIN_PATH_DATA;
  const run = spawnSync(vitest, ['run', UI_TEST], { cwd: ui, encoding: 'utf8', env, maxBuffer: 64 * 1024 * 1024 });
  return { ok: run.status === 0, detail: run.status === 0 ? null : tail(`${run.stdout ?? ''}\n${run.stderr ?? ''}`, 25) };
}

export function thinPath({ root = process.cwd(), stage, rustPackages = [] }) {
  const commit = resolveCommit(root, 'HEAD');
  const result = { commit, mode: stage, stages: {}, failed: null, detail: null };
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'thin-path-'));
  try {
    let data = null;
    if (stage === 'all') {
      data = path.join(tmp, 'engine-data.json');
      const rust = rustStages(root, data, rustPackages);
      Object.assign(result, { stages: rust.stages, failed: rust.failed, detail: rust.detail });
      if (rust.failed) {
        result.stages['mod05-ui'] = 'not run';
        return result;
      }
    }
    const ui = uiStage(root, data);
    result.stages['mod05-ui'] = ui.ok ? 'pass' : 'fail';
    if (ui.ok && data) process.stdout.write('thin-path: store reduced numbered events and marks to the completed thread\n');
    if (!ui.ok) Object.assign(result, { failed: 'mod05-ui', detail: ui.detail });
    return result;
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

export function renderText(result) {
  const stages = Object.entries(result.stages).map(([s, v]) => `${s} ${v}`).join(', ');
  const head = `thin-path: commit ${result.commit} mode ${result.mode}: ${stages}`;
  return result.failed ? `${head}\nthin-path: stage ${result.failed} failed\n${result.detail ?? ''}\n` : `${head}\n`;
}

function main(argv) {
  const opts = { root: process.cwd() };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--stage': 'stage', '--root': 'root', '--output': 'output', '--rust-packages': 'rustPackages' }[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else {
      opts.bad = argv[i];
    }
  }
  if (opts.bad !== undefined || !['all', 'mod05'].includes(opts.stage)) {
    console.error('usage: thin-path.mjs --stage all|mod05 [--rust-packages "<pkg> ..."] [--root <dir>] [--output <file>]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  opts.rustPackages = (opts.rustPackages ?? '').split(/[\s,]+/).filter(Boolean);
  const result = thinPath(opts);
  if (opts.output) {
    fs.mkdirSync(path.dirname(path.resolve(opts.output)), { recursive: true });
    fs.writeFileSync(opts.output, `${JSON.stringify({ commit: result.commit, mode: result.mode, stages: result.stages, failed: result.failed }, null, 2)}\n`);
  }
  process.stdout.write(renderText(result));
  process.exit(result.failed ? 1 : 0);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
