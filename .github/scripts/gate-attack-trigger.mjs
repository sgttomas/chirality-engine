#!/usr/bin/env node
// When `harness` runs the gate-attack suite (DEL-01-03 REQ-004): on every
// push and dispatch, and on a pull request whose diff touches `.github/`,
// execution/PRODUCT_STRUCTURE.md or a dependency manifest.
//
//   node .github/scripts/gate-attack-trigger.mjs --event <name> [--base <rev>] [--head <rev>] [--root <dir>] [--github-output <file>]
//
// A pull request whose pair cannot be read runs the suite.

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { resolvePair } from './changed-lines.mjs';
import { changedFiles } from './git-diff.mjs';
import { STRUCTURE_FILE } from './gate-route.mjs';

const MANIFEST = /(?:^|\/)(?:Cargo\.toml|Cargo\.lock|package\.json|package-lock\.json)$/;

// Why `file` runs the suite, or null.
export function fileTrigger(file) {
  if (file.startsWith('.github/')) return `${file} is under .github/`;
  if (file === STRUCTURE_FILE) return `${file} is the product structure`;
  if (MANIFEST.test(file)) return `${file} is a dependency manifest`;
  return null;
}

// `{ run, reason }` for a list of changed paths of a pull request.
export function filesTrigger(files) {
  for (const f of files) {
    const why = fileTrigger(f);
    if (why) return { run: true, reason: why };
  }
  return { run: false, reason: 'no change under .github/, to the product structure or to a dependency manifest' };
}

export function decide({ root = process.cwd(), event, base, head }) {
  if (event !== 'pull_request') return { run: true, reason: `${event || 'no event'}: runs on every push and dispatch` };
  if (!base || !head) return { run: true, reason: 'no commit pair' };
  let pair;
  try {
    pair = resolvePair(root, base, head);
  } catch {
    return { run: true, reason: `commits ${base} and ${head} cannot both be read` };
  }
  return filesTrigger(changedFiles(root, pair.mergeBase, pair.head).map((c) => c.path));
}

function main(argv) {
  const opts = { root: process.cwd() };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--event': 'event', '--base': 'base', '--head': 'head', '--root': 'root', '--github-output': 'githubOutput' }[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else {
      console.error(`gate-attack-trigger: unknown argument ${argv[i]}\nusage: gate-attack-trigger.mjs --event <name> [--base <rev>] [--head <rev>] [--root <dir>] [--github-output <file>]`);
      process.exit(2);
    }
  }
  if (opts.event === undefined) {
    console.error('gate-attack-trigger: --event is required');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  const result = decide(opts);
  if (opts.githubOutput) fs.appendFileSync(opts.githubOutput, `run=${result.run}\n`);
  console.log(`gate-attacks: ${result.run ? 'run' : 'skip'} (${result.reason})`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
