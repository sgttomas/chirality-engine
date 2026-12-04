// Scratch git repositories for gate-scripts.test.mjs: a committed copy of
// this repository's tracked files, cloned once per case and edited there.

import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { trackedFiles } from './boundary-check.mjs';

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
  return execFileSync('git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', '-c', 'init.defaultBranch=main', ...args], {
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
  sh(dir, ['clone', '-q', base, '.']);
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
