#!/usr/bin/env node
// Source times for the restored Cargo cache (DEL-01-02 REQ-008). A checkout
// gives every file the checkout's time, newer than any cached build, so Cargo
// would rebuild every workspace crate on each run.
//
//   node .github/scripts/cache-mtimes.mjs restore [--root <dir>] [--target <dir>]
//   node .github/scripts/cache-mtimes.mjs stamp [--root <dir>] [--target <dir>]
//
// `restore`, right after the cache is restored and before any build, records
// when this job's builds begin, and sets each tracked file whose content is
// the same as at the commit the cache was stamped with to the time that
// job's builds began; every other file keeps the checkout's time. `stamp`,
// before the cache is saved, records the commit and that start time.
//
// Cargo rebuilds a unit when one of its sources is newer than the start of
// the unit's last build. A unit the stamping job built started after its
// start time, so it is reused while its sources are unchanged; a unit left
// from an earlier job (one that job did not rebuild) started before it, so
// it is rebuilt; a changed file is newer than every cached unit.

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { git } from './git-diff.mjs';

export const META = '.gate-cache-meta.json';
export const START = '.gate-build-start';

const zList = (text) => text.split('\0').filter(Boolean);

function readJson(file) {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return null;
  }
}

function isCommit(root, sha) {
  if (typeof sha !== 'string' || !/^[0-9a-f]{40}$/.test(sha)) return false;
  try {
    git(root, ['cat-file', '-e', `${sha}^{commit}`]);
    return true;
  } catch {
    return false;
  }
}

// Tracked files whose working-tree content differs from HEAD.
function dirtyFiles(root) {
  return zList(git(root, ['diff', '--name-only', '-z', '--no-renames', 'HEAD']));
}

export function restore({ root = process.cwd(), target = path.join(root, 'target'), now = Date.now() }) {
  const started = Math.floor(now / 1000) - 1;
  const meta = readJson(path.join(target, META));
  fs.mkdirSync(target, { recursive: true });
  fs.writeFileSync(path.join(target, START), `${started}\n`);
  const result = { sha: meta?.sha ?? null, started: meta?.started ?? null, kept: 0, changed: 0, reason: null };
  if (!meta) return { ...result, reason: 'no stamp in the cache' };
  if (!Number.isInteger(meta.started) || meta.started <= 0 || meta.started >= started) return { ...result, reason: 'the stamp has no usable start time' };
  if (!isCommit(root, meta.sha)) return { ...result, reason: `${meta.sha} is not a commit here` };
  // Against the working tree, so uncommitted edits count as changes too.
  const changed = new Set([...zList(git(root, ['diff', '--name-only', '-z', '--no-renames', meta.sha])), ...(Array.isArray(meta.dirty) ? meta.dirty : [])]);
  const time = new Date(meta.started * 1000);
  for (const file of zList(git(root, ['ls-files', '-z']))) {
    if (changed.has(file)) {
      result.changed += 1;
      continue;
    }
    const abs = path.join(root, file);
    let stat;
    try {
      stat = fs.lstatSync(abs);
    } catch {
      continue;
    }
    if (!stat.isFile() && !stat.isSymbolicLink()) continue;
    fs.lutimesSync(abs, time, time);
    result.kept += 1;
  }
  return result;
}

export function stamp({ root = process.cwd(), target = path.join(root, 'target') }) {
  const started = Number(readJson(path.join(target, START)));
  const metaFile = path.join(target, META);
  fs.rmSync(path.join(target, START), { force: true });
  if (!Number.isInteger(started) || started <= 0) {
    fs.rmSync(metaFile, { force: true });
    return null;
  }
  const meta = { sha: git(root, ['rev-parse', 'HEAD']).trim(), started, dirty: dirtyFiles(root) };
  fs.writeFileSync(metaFile, `${JSON.stringify(meta)}\n`);
  return meta;
}

function main(argv) {
  const [command, ...rest] = argv;
  const opts = { root: process.cwd() };
  for (let i = 0; i < rest.length; i += 1) {
    const key = { '--root': 'root', '--target': 'target' }[rest[i]];
    if (key && rest[i + 1] !== undefined) {
      opts[key] = path.resolve(rest[i + 1]);
      i += 1;
    } else {
      opts.bad = rest[i];
    }
  }
  if (opts.bad !== undefined || !['restore', 'stamp'].includes(command)) {
    console.error('usage: cache-mtimes.mjs restore|stamp [--root <dir>] [--target <dir>]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  if (command === 'restore') {
    const r = restore(opts);
    console.log(r.reason ? `cache-mtimes: every file keeps the checkout's time (${r.reason})` : `cache-mtimes: ${r.kept} files as built at ${r.sha}, ${r.changed} changed since`);
  } else {
    const meta = stamp(opts);
    console.log(meta ? `cache-mtimes: stamped ${meta.sha}, builds from ${meta.started}` : 'cache-mtimes: no build start recorded; no stamp');
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
