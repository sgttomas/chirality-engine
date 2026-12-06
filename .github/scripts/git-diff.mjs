// Reads a commit pair's diff for the PR router, with every git setting that
// could change the result pinned, so the same pair always reads the same.

import { execFileSync, spawnSync } from 'node:child_process';

// Settings from outside the commit pair (system, global, local and process
// configuration, attributes, replace refs) cannot reach these commands.
const PINNED = [
  '-c', 'core.quotePath=false',
  '-c', 'core.bigFileThreshold=512m',
  '-c', 'core.attributesFile=/dev/null',
  '-c', 'diff.relative=false',
  '-c', 'diff.noprefix=false',
  '-c', 'diff.mnemonicPrefix=false',
  '-c', 'diff.renames=false',
  '-c', 'diff.algorithm=myers',
  '-c', 'diff.interHunkContext=0',
  '-c', 'diff.suppressBlankEmpty=false',
  '-c', 'diff.orderFile=/dev/null',
  '-c', 'diff.external=',
];

// Git's messages in English, so a warning reads the same under any locale;
// the character type (and so UTF-8 paths) is left as it is.
function isolatedEnv() {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (/^GIT_(?:CONFIG(?:_.*)?|DIFF_OPTS|EXTERNAL_DIFF|ATTR_SOURCE|REPLACE_REF_BASE)$/.test(k)) continue;
    if (k === 'LC_ALL' || k === 'LANGUAGE') continue;
    env[k] = v;
  }
  if (process.env.LC_ALL && !env.LC_CTYPE) env.LC_CTYPE = process.env.LC_ALL;
  return { ...env, LC_MESSAGES: 'C', GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: '/dev/null', GIT_NO_REPLACE_OBJECTS: '1' };
}

export function git(root, args, options = {}) {
  return execFileSync('git', [...PINNED, ...args], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
    stdio: ['ignore', 'pipe', 'pipe'],
    env: isolatedEnv(),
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
    return git(root, ['cat-file', 'blob', `${rev}:${file}`]);
  } catch {
    return null;
  }
}

const DIFF_FLAGS = [
  '--no-renames',
  '--no-color',
  '--no-ext-diff',
  '--no-textconv',
  '--text',
  '--submodule=short',
  '--diff-algorithm=myers',
  '--indent-heuristic',
  '--ignore-submodules=none',
];

// Lines of one patch section. `--text` keeps git's own binary guess (which
// local settings move) out; a section holding a NUL byte is binary content
// and carries no lines.
function parseHunks(section) {
  const removed = [];
  const added = [];
  if (section.includes('\0')) return { removed, added };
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

// The path of a `diff --git a/<p> b/<p>` header (renames are off, so both
// sides name the same path), unquoting git's C-style quoting.
function sectionPath(section) {
  const header = section.slice('diff --git '.length, section.indexOf('\n') === -1 ? undefined : section.indexOf('\n'));
  if (!header.startsWith('"')) return header.slice(2, 2 + (header.length - 5) / 2);
  const bytes = [];
  for (let i = 1; i < header.length && header[i] !== '"'; i += 1) {
    if (header[i] !== '\\') {
      bytes.push(...Buffer.from(header[i]));
      continue;
    }
    i += 1;
    if (/[0-7]/.test(header[i])) {
      bytes.push(parseInt(header.slice(i, i + 3), 8));
      i += 2;
    } else {
      bytes.push(({ a: 7, b: 8, t: 9, n: 10, v: 11, f: 12, r: 13 })[header[i]] ?? header.charCodeAt(i));
    }
  }
  return Buffer.from(bytes).toString('utf8').slice(2);
}

// Every file changed from `from` to `to`: `{ path, status, removed, added }`,
// where status is A, D, M or T and removed/added carry base and head line
// numbers. A type change (file to symlink) gives two patch sections for one path.
export function changedFiles(root, from, to) {
  const names = git(root, ['diff', ...DIFF_FLAGS, '--name-status', '-z', from, to, '--'])
    .split('\0')
    .filter((s, i, all) => s !== '' || i < all.length - 1);
  const entries = [];
  for (let i = 0; i + 1 < names.length; i += 2) {
    entries.push({ status: names[i][0], path: names[i + 1] });
  }
  const patch = git(root, ['diff', ...DIFF_FLAGS, '-U0', '--src-prefix=a/', '--dst-prefix=b/', from, to, '--']);
  const byPath = new Map();
  for (const section of patch.split(/^(?=diff --git )/m).filter((s) => s.startsWith('diff --git '))) {
    const file = sectionPath(section);
    byPath.set(file, [...(byPath.get(file) ?? []), section]);
  }
  const listed = new Set(entries.map((e) => e.path));
  const stray = [...byPath.keys()].filter((p) => !listed.has(p));
  const missing = entries.filter((e) => !byPath.has(e.path)).map((e) => e.path);
  if (stray.length > 0 || missing.length > 0) {
    throw new Error(`git diff patches do not match its file list (unlisted: ${stray.join(', ') || '-'}; without a patch: ${missing.join(', ') || '-'})`);
  }
  return entries.map((entry) => {
    const parts = byPath.get(entry.path).map(parseHunks);
    return { ...entry, removed: parts.flatMap((p) => p.removed), added: parts.flatMap((p) => p.added) };
  });
}

// Rename detection for `renames` alone; routing and every other reader keep
// renames off. No `-C` and no `diff.renames=copies`, so a copy is an added
// file. The limit is high enough that a crate's move never falls back to no
// detection; if it would, the call fails instead.
const RENAME_LIMIT = 10000;
export const RENAME_SIMILARITY = 90;

// Files git finds moved from `from` to `to` at RENAME_SIMILARITY% or more:
// `[{ from: oldPath, path, removed, added, binary }]`, `removed`/`added` the
// lines the move changed (none when it moved the file unchanged); `binary`
// when that change holds a NUL byte, which leaves its lines unread.
export function renames(root, from, to, { limit = RENAME_LIMIT } = {}) {
  const run = spawnSync('git', [
    ...PINNED,
    '-c', 'diff.renames=true',
    '-c', `diff.renameLimit=${limit}`,
    'diff', ...DIFF_FLAGS.filter((f) => f !== '--no-renames'),
    `--find-renames=${RENAME_SIMILARITY}%`, `-l${limit}`,
    '--name-status', '-z', from, to, '--',
  ], { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, env: isolatedEnv() });
  const stderr = (run.stderr ?? '').trim();
  if (run.status !== 0) throw new Error(`git diff (renames) exited ${run.status ?? run.signal}: ${stderr}`);
  if (/rename detection was skipped|too many files|renameLimit/i.test(stderr)) throw new Error(`git skipped rename detection: ${stderr}`);
  const tokens = run.stdout.split('\0');
  const out = [];
  for (let i = 0; i < tokens.length && tokens[i] !== '';) {
    const status = tokens[i];
    if (/^[RC]/.test(status)) {
      if (status[0] === 'R') out.push({ from: tokens[i + 1], path: tokens[i + 2] });
      i += 3;
    } else {
      i += 2;
    }
  }
  return out.map((r) => {
    const section = git(root, ['diff', ...DIFF_FLAGS, '-U0', `${from}:${r.from}`, `${to}:${r.path}`]);
    return { ...r, ...parseHunks(section), binary: section.includes('\0') };
  });
}
