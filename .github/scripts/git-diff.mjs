// Reads a commit pair's diff for the PR router, with every git setting that
// could change the result pinned, so the same pair always reads the same.

import { execFileSync } from 'node:child_process';

const PINNED = [
  '-c', 'core.quotePath=false',
  '-c', 'diff.relative=false',
  '-c', 'diff.noprefix=false',
  '-c', 'diff.mnemonicPrefix=false',
  '-c', 'diff.external=',
];

export function git(root, args, options = {}) {
  return execFileSync('git', [...PINNED, ...args], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
    stdio: ['ignore', 'pipe', 'pipe'],
    ...options,
  });
}

export function resolveCommit(root, rev) {
  return git(root, ['rev-parse', '--verify', '--quiet', '--end-of-options', `${rev}^{commit}`]).trim();
}

export function mergeBase(root, base, head) {
  return git(root, ['merge-base', base, head]).trim();
}

// The file's text at `rev`, or null when it does not exist there.
export function showFile(root, rev, file) {
  try {
    return git(root, ['show', `${rev}:${file}`]);
  } catch {
    return null;
  }
}

const DIFF_FLAGS = [
  '--no-renames',
  '--no-color',
  '--no-ext-diff',
  '--no-textconv',
  '--diff-algorithm=myers',
  '--indent-heuristic',
  '--ignore-submodules=none',
];

function parseHunks(section) {
  const removed = [];
  const added = [];
  let oldLine = 0;
  let newLine = 0;
  let inHunk = false;
  for (const line of section.split('\n')) {
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (h) {
      oldLine = Number(h[1]);
      newLine = Number(h[2]);
      inHunk = true;
      continue;
    }
    if (!inHunk) continue;
    if (line.startsWith('-')) {
      removed.push({ line: oldLine, text: line.slice(1) });
      oldLine += 1;
    } else if (line.startsWith('+')) {
      added.push({ line: newLine, text: line.slice(1) });
      newLine += 1;
    } else if (line.startsWith(' ')) {
      oldLine += 1;
      newLine += 1;
    }
  }
  return { removed, added };
}

// Every file changed from `from` to `to`: `{ path, status, removed, added }`,
// where status is A, D, M or T and removed/added carry base and head line numbers.
export function changedFiles(root, from, to) {
  const names = git(root, ['diff', ...DIFF_FLAGS, '--name-status', '-z', from, to, '--'])
    .split('\0')
    .filter((s, i, all) => s !== '' || i < all.length - 1);
  const entries = [];
  for (let i = 0; i + 1 < names.length; i += 2) {
    entries.push({ status: names[i][0], path: names[i + 1] });
  }
  const patch = git(root, ['diff', ...DIFF_FLAGS, '-U0', '--src-prefix=a/', '--dst-prefix=b/', from, to, '--']);
  const sections = patch.split(/^(?=diff --git )/m).filter((s) => s.startsWith('diff --git '));
  if (sections.length !== entries.length) {
    throw new Error(`git diff listed ${entries.length} files but produced ${sections.length} patches`);
  }
  return entries.map((entry, i) => ({ ...entry, ...parseHunks(sections[i]) }));
}
