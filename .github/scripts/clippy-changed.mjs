#!/usr/bin/env node
// Clippy on the changed lines (DEL-01-02 REQ-002): runs
// `cargo clippy --workspace --all-targets --locked` over every target, on
// every engine-route change (a manifest can turn a lint into an error), and
// fails on any error, any failed run, and any warning one of whose spans
// (macro expansions included) lies on a line the commit pair adds or
// modifies. Warnings on lines the pair leaves alone (from a newer toolchain's
// lints) are listed and do not fail.
//
//   node .github/scripts/clippy-changed.mjs --base <rev> --head <rev> [--root <dir>] [--json]

import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { resolvePair } from './changed-lines.mjs';
import { changedFiles } from './git-diff.mjs';

// `Map<file, Set<line>>` of the Rust lines the pair adds or modifies.
export function changedRustLines(root, base, head) {
  const pair = resolvePair(root, base, head);
  const lines = new Map();
  for (const c of changedFiles(root, pair.mergeBase, pair.head)) {
    if (c.status !== 'D' && c.path.endsWith('.rs')) lines.set(c.path, new Set(c.added.map((a) => a.line)));
  }
  return { pair, lines };
}

// Every span of a diagnostic and of its child notes and suggestions (a lint
// may put the changed line only there), each macro expansion's call site included.
function spansOf(m) {
  const out = [];
  const add = (span) => {
    for (let s = span; s; s = s.expansion?.span) out.push({ file: s.file_name, from: s.line_start, to: s.line_end });
  };
  const visit = (d) => {
    for (const span of d.spans ?? []) add(span);
    for (const c of d.children ?? []) visit(c);
  };
  visit(m);
  return out;
}

// Diagnostics from cargo's JSON messages, one per rendered text.
export function diagnostics(stdout) {
  const seen = new Map();
  for (const raw of stdout.split('\n')) {
    if (!raw.startsWith('{')) continue;
    let msg;
    try {
      msg = JSON.parse(raw);
    } catch {
      continue;
    }
    if (msg.reason !== 'compiler-message' || !['warning', 'error'].includes(msg.message?.level)) continue;
    const m = msg.message;
    const spans = m.spans ?? [];
    const all = spansOf(m);
    if (all.length === 0 && m.level === 'warning') continue;
    const primary = spans.find((s) => s.is_primary) ?? spans[0] ?? null;
    const key = m.rendered ?? m.message;
    if (!seen.has(key)) {
      seen.set(key, {
        level: m.level,
        code: m.code?.code ?? null,
        message: m.message,
        file: primary?.file_name ?? null,
        from: primary?.line_start ?? 0,
        to: primary?.line_end ?? 0,
        spans: all,
      });
    }
  }
  return [...seen.values()];
}

export function judge(found, lines) {
  const touches = (s) => {
    const changed = s.file && lines.get(s.file);
    if (!changed) return false;
    for (let n = s.from; n <= s.to; n += 1) if (changed.has(n)) return true;
    return false;
  };
  const onChanged = (d) => (d.spans ?? [d]).some(touches);
  const failing = found.filter((d) => d.level === 'error' || onChanged(d));
  const standing = found.filter((d) => !failing.includes(d));
  return { failing, standing, ok: failing.length === 0 };
}

export function clippyChanged({ root = process.cwd(), base, head }) {
  const { pair, lines } = changedRustLines(root, base, head);
  const run = spawnSync('cargo', ['clippy', '--workspace', '--all-targets', '--locked', '--message-format=json'], {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    maxBuffer: 256 * 1024 * 1024,
  });
  const found = diagnostics(run.stdout ?? '');
  const result = { base: pair.base, head: pair.head, ...judge(found, lines) };
  if (run.status !== 0) {
    result.failing.push({ level: 'error', code: null, message: `cargo clippy exited ${run.status ?? run.signal ?? run.error?.message}`, file: null, from: 0, to: 0 });
    result.ok = false;
  }
  return result;
}

const where = (d) => (d.file ? `${d.file}:${d.from}` : '-');

export function renderText(result) {
  const lines = [`clippy-changed: ${result.failing.length} on changed lines or errors, ${result.standing.length} standing warnings elsewhere`];
  for (const d of result.standing) lines.push(`  standing: ${where(d)}: ${d.code ?? d.level}: ${d.message}`);
  for (const d of result.failing) lines.push(`${d.level}: ${where(d)}: ${d.code ?? ''} ${d.message}`.replace(/ {2,}/g, ' '));
  return `${lines.join('\n')}\n`;
}

function main(argv) {
  const opts = { root: process.cwd(), json: false };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--base': 'base', '--head': 'head', '--root': 'root' }[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else if (argv[i] === '--json') {
      opts.json = true;
    } else {
      opts.bad = argv[i];
    }
  }
  if (opts.bad !== undefined || !opts.base || !opts.head) {
    console.error('usage: clippy-changed.mjs --base <rev> --head <rev> [--root <dir>] [--json]');
    process.exit(2);
  }
  opts.root = path.resolve(opts.root);
  const result = clippyChanged(opts);
  process.stdout.write(opts.json ? `${JSON.stringify(result, null, 2)}\n` : renderText(result));
  process.exit(result.ok ? 0 : 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
