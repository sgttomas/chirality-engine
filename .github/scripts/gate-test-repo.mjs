// Scratch git repositories for gate-scripts.test.mjs: a committed copy of
// this repository's tracked files, cloned once per case and edited there.

import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { trackedFiles } from './boundary-check.mjs';
import { dependents, workspaceAt } from './gate-route.mjs';

export const SCRIPTS = path.dirname(fileURLToPath(import.meta.url));
export const REPO = path.resolve(SCRIPTS, '../..');

const made = [];
const GIT_ENV = {
  ...process.env,
  GIT_AUTHOR_NAME: 'gate-test',
  GIT_AUTHOR_EMAIL: 'gate-test@example.invalid',
  GIT_COMMITTER_NAME: 'gate-test',
  GIT_COMMITTER_EMAIL: 'gate-test@example.invalid',
  GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z',
  GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z',
  GIT_CONFIG_NOSYSTEM: '1',
};

export function sh(dir, args) {
  return execFileSync('git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', '-c', 'init.defaultBranch=main', '-c', 'gc.auto=0', ...args], {
    cwd: dir,
    env: GIT_ENV,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

function tempDir() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'gate-scripts-'));
  made.push(dir);
  return dir;
}

// A committed copy of every tracked file of this checkout.
export function makeBaseRepo() {
  const dir = tempDir();
  for (const file of trackedFiles(REPO)) {
    const src = path.join(REPO, file);
    if (!fs.existsSync(src)) continue;
    fs.mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
    fs.copyFileSync(src, path.join(dir, file));
  }
  sh(dir, ['init', '-q']);
  sh(dir, ['add', '-A']);
  sh(dir, ['commit', '-q', '-m', 'base']);
  return dir;
}

export function cloneRepo(base) {
  const dir = tempDir();
  sh(dir, ['clone', '--shared', '-q', base, '.']);
  return dir;
}

export function cleanup() {
  for (const dir of made.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
}

export function read(dir, file) {
  return fs.readFileSync(path.join(dir, file), 'utf8');
}

export function write(dir, file, text) {
  fs.mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
  fs.writeFileSync(path.join(dir, file), text);
}

export function append(dir, file, text) {
  write(dir, file, read(dir, file) + text);
}

// Replaces `from` (which must occur exactly once) in `file`.
export function replaceOnce(dir, file, from, to) {
  const text = read(dir, file);
  const at = text.indexOf(from);
  if (at === -1 || text.indexOf(from, at + 1) !== -1) throw new Error(`${file}: "${from}" does not occur exactly once`);
  write(dir, file, text.slice(0, at) + to + text.slice(at + from.length));
}

export function stage(dir) {
  sh(dir, ['add', '-A']);
}

export function commit(dir, message) {
  sh(dir, ['add', '-A']);
  sh(dir, ['commit', '-q', '--allow-empty', '-m', message]);
  return sh(dir, ['rev-parse', 'HEAD']).trim();
}

export function runScript(script, args, cwd = REPO, env = {}) {
  return spawnSync(process.execPath, [path.join(SCRIPTS, script), ...args], { cwd, encoding: 'utf8', env: { ...process.env, ...env } });
}

// The live workspace, read as the gate reads it: every crate in member order,
// the crate holding a file, and the crates a change to that file reaches.
export function manifestFixture(files) {
  const dir = tempDir();
  for (const [file, text] of Object.entries(files)) {
    write(dir, file, text);
    if (file.endsWith('/Cargo.toml')) write(dir, path.join(path.dirname(file), 'src/lib.rs'), '');
  }
  return dir;
}

export const WORKSPACE = workspaceAt(REPO);
export const ALL_CRATES = WORKSPACE.map((c) => c.name);
export const ownerOf = (file) => WORKSPACE.find((c) => file.startsWith(`${c.dir}/`)).name;
export const reach = (file) => dependents(WORKSPACE, [ownerOf(file)]);

// A workspace of five crates, each kind of edge among them: a path dependency,
// a development dependency, and one inherited from [workspace.dependencies].
export const SYNTHETIC_WORKSPACE = {
  'Cargo.toml': '[workspace]\nmembers = ["crates/core", "crates/adapters", "crates/install", "crates/mcp", "crates/app/"]\n\n[workspace.dependencies]\ncore = { path = "crates/core" }\n',
  'crates/core/Cargo.toml': '[package]\nname = "core"\n',
  'crates/adapters/Cargo.toml': '[package]\nname = "adapters"\n\n[dependencies]\ncore = { path = "../core" }\n',
  'crates/install/Cargo.toml': '[package]\nname = "install"\n\n[dev-dependencies]\nadapters = { path = "../adapters" }\n',
  'crates/mcp/Cargo.toml': '[package]\nname = "mcp"\n\n[dependencies]\ncore.workspace = true\n',
  'crates/app/Cargo.toml': '[package]\nname = "app"\n\n[dependencies]\ninstall = { path = "../install" }\nmcp = { path = "../mcp" }\n',
};

export const FORWARD_METADATA = `if (process.argv[2] === 'metadata') {
  const env = { ...process.env, PATH: process.env.PATH.split(require('node:path').delimiter).slice(1).join(require('node:path').delimiter) };
  const result = require('node:child_process').spawnSync('cargo', process.argv.slice(2), { stdio: 'inherit', env });
  process.exit(result.status ?? 2);
}`;

// A stand-in `cargo` on PATH: logs its arguments, prints `out`, exits `status`.
export function stubCargo({ out = '', status = 0 } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stub-cargo-'));
  write(dir, 'out.txt', out);
  write(dir, 'cargo', `#!/usr/bin/env node\nconst fs = require('fs');\n${FORWARD_METADATA}\nfs.appendFileSync(${JSON.stringify(path.join(dir, 'log.txt'))}, JSON.stringify(process.argv.slice(2)) + '\\n');\nprocess.stdout.write(fs.readFileSync(${JSON.stringify(path.join(dir, 'out.txt'))}, 'utf8'));\nprocess.exit(${status});\n`);
  fs.chmodSync(path.join(dir, 'cargo'), 0o755);
  const calls = () => (fs.existsSync(path.join(dir, 'log.txt')) ? read(dir, 'log.txt').trim().split('\n').map((l) => JSON.parse(l)) : []);
  return { env: { PATH: `${dir}${path.delimiter}${process.env.PATH}` }, calls, done: () => fs.rmSync(dir, { recursive: true, force: true }) };
}
