#!/usr/bin/env node
// PR diff router (Node 24, zero dependencies): sorts a commit pair into
// `ordinary` or `targeted-examination` with every reason that applies. The
// verdict routes review; it is not a merge decision.
//
//   node .github/scripts/pr-router.mjs --base <rev> --head <rev> [--root <dir>] [--json]
//
// The diff runs from the merge base of the pair to the head (as base...head).

import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { STRUCTURE_PATH, parseStructure } from './product-structure.mjs';
import { changedFiles, mergeBase, resolveCommit, showFile } from './git-diff.mjs';
import { triggerA, triggerB, triggerC, triggerD, triggerE, triggerF } from './router-triggers.mjs';

const TRIGGERS = {
  a: 'test, fixture or gate weakened or deleted',
  b: 'suppression marker added',
  c: 'product structure or Interface file edited',
  d: 'ScopeOfWork acceptance, verification or matrix edited',
  e: 'HighConsequence Module edited',
  f: 'standing rules or product meaning edited',
};

function structureAt(root, rev, side, reasons) {
  const text = showFile(root, rev, STRUCTURE_PATH);
  if (text === null) {
    reasons.push({ trigger: 'c', file: STRUCTURE_PATH, line: 0, detail: `absent at ${side}; routed by no structure there` });
    return null;
  }
  const { structure, problems } = parseStructure(text);
  if (problems.length > 0) {
    reasons.push({ trigger: 'c', file: STRUCTURE_PATH, line: 0, detail: `does not parse at ${side} (${problems.length} problems; first: ${problems[0].message})` });
  }
  return structure;
}

function byteCompare(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function route({ root = process.cwd(), base, head }) {
  const baseSha = resolveCommit(root, base);
  const headSha = resolveCommit(root, head);
  const from = mergeBase(root, baseSha, headSha);
  const reasons = [];
  const structures = [structureAt(root, from, 'base', reasons), structureAt(root, headSha, 'head', reasons)].filter(Boolean);
  const changes = changedFiles(root, from, headSha);
  for (const change of changes) {
    const texts = { base: () => showFile(root, from, change.path), head: () => showFile(root, headSha, change.path) };
    reasons.push(...triggerA(change, texts), ...triggerB(change, texts), ...triggerC(change, structures), ...triggerE(change, structures), ...triggerF(change));
    if (path.posix.basename(change.path) === 'ScopeOfWork.md') {
      reasons.push(...triggerD(change, showFile(root, from, change.path), showFile(root, headSha, change.path)));
    }
  }
  reasons.sort(
    (x, y) => byteCompare(x.trigger, y.trigger) || byteCompare(x.file, y.file) || x.line - y.line || byteCompare(x.detail, y.detail)
  );
  const seen = new Set();
  const unique = reasons.filter((r) => {
    const key = `${r.trigger}\0${r.file}\0${r.detail}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  return {
    verdict: unique.length > 0 ? 'targeted-examination' : 'ordinary',
    base: baseSha,
    head: headSha,
    mergeBase: from,
    changedFiles: changes.length,
    reasons: unique.map((r) => ({ trigger: r.trigger, file: r.file, detail: r.detail })),
  };
}

export function renderText(result) {
  const lines = [
    `verdict: ${result.verdict}`,
    `base: ${result.base}`,
    `head: ${result.head}`,
    `merge-base: ${result.mergeBase}`,
    `changed files: ${result.changedFiles}`,
  ];
  const fired = [...new Set(result.reasons.map((r) => r.trigger))];
  for (const t of fired) lines.push(`trigger (${t}): ${TRIGGERS[t]}`);
  for (const r of result.reasons) lines.push(`(${r.trigger}) ${r.file}: ${r.detail}`);
  return `${lines.join('\n')}\n`;
}

export function renderJson(result) {
  return `${JSON.stringify(result, null, 2)}\n`;
}

function main(argv) {
  const opts = { root: process.cwd(), json: false };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if ((a === '--base' || a === '--head' || a === '--root') && argv[i + 1] !== undefined) {
      opts[a.slice(2)] = a === '--root' ? path.resolve(argv[i + 1]) : argv[i + 1];
      i += 1;
    } else if (a === '--json') {
      opts.json = true;
    } else {
      opts.bad = a;
    }
  }
  if (opts.bad !== undefined || !opts.base || !opts.head) {
    console.error('usage: pr-router.mjs --base <rev> --head <rev> [--root <dir>] [--json]');
    process.exit(2);
  }
  let result;
  try {
    result = route(opts);
  } catch (err) {
    console.error(`pr-router: ${String(err.stderr || err.message).trim()}`);
    process.exit(2);
  }
  process.stdout.write(opts.json ? renderJson(result) : renderText(result));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
