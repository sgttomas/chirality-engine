#!/usr/bin/env node
// Warrant check (DEL-01-02 REQ-001): every step of the required job carries a
// purpose warrant, and every item a warrant names exists.
//
//   node .github/scripts/warrant-check.mjs [--root <dir>] [--workflow <file>] [--job <id>]
//
// A warrant is the comment line directly above a step, at the step's indent:
//
//   # Warrant: <reference>; <reference> — <what the step holds>
//
// where each reference is one of
//   DEL-nn-nn AC-nnn [AC-nnn ...]   acceptance criteria in that Deliverable's ScopeOfWork.md
//   IF-nn                           an Interface (its MustHold) in execution/PRODUCT_STRUCTURE.md
//   structure: <rule>               a rule defined in execution/PRODUCT_STRUCTURE.md (`*<rule>.*` or `### <rule>`)
//   defect: <path>[#<text>]         the check that reproduces a fixed defect (a tracked file, holding <text>)
//
// A step with `continue-on-error: true` cannot fail the job and needs none.

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { STRUCTURE_PATH, parseStructure, splitRow } from './product-structure.mjs';

const WARRANT = /^#\s*Warrant:\s*(.+?)\s+—\s+(\S.*)$/;
const indentOf = (line) => line.length - line.trimStart().length;
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
// A block sequence item: `- key: ...`, `- value` or `-` alone (its mapping on the lines below).
const ITEM = /^-(?:\s|$)/;
// A value that opens a block scalar (`|`, `>-`, `|2+`, ...), with an optional comment.
const BLOCK_SCALAR = /(?:^|:\s|^-\s)\s*[|>](?:[1-9][+-]?|[+-][1-9]?)?\s*(?:#.*)?$/;

// Per line, whether it is YAML structure: not blank, not a comment and not
// the body of a block scalar (whose lines are text, whatever they hold).
export function structuralLines(lines) {
  const structural = lines.map(() => false);
  let body = -1;
  for (let i = 0; i < lines.length; i += 1) {
    const l = lines[i];
    if (l.trim() === '') continue;
    if (body !== -1 && indentOf(l) > body) continue;
    body = -1;
    if (l.trim().startsWith('#')) continue;
    structural[i] = true;
    const t = l.trimStart();
    if (BLOCK_SCALAR.test(t)) {
      // The node's own indent: past any `- ` sequence markers before its key.
      const marker = /^(?:-\s+)*/.exec(t)[0].length;
      body = indentOf(l) + (/^-\s+[|>]/.test(t) ? 0 : marker);
    }
  }
  return structural;
}

// The steps of job `job`: `[{ line, name, warrant, canFail }]` (1-based lines).
export function jobSteps(text, job) {
  const lines = text.split('\n');
  const isNode = structuralLines(lines);
  const key = (name) => new RegExp(`^${escape(name)}:\\s*(?:#.*)?$`);
  const next = (from, to = lines.length) => {
    for (let i = from; i < to; i += 1) if (isNode[i]) return i;
    return -1;
  };
  // The end of the block of the node at `at`: the next node at its indent or less.
  const endOf = (at) => {
    for (let i = at + 1; i < lines.length; i += 1) if (isNode[i] && indentOf(lines[i]) <= indentOf(lines[at])) return i;
    return lines.length;
  };
  // The key `name` among the direct children of the mapping opened at `at`.
  const child = (at, name) => {
    const first = next(at + 1, endOf(at));
    if (first === -1) return -1;
    const indent = indentOf(lines[first]);
    for (let i = first; i < endOf(at); i += 1) if (isNode[i] && indentOf(lines[i]) === indent && key(name).test(lines[i].trimStart())) return i;
    return -1;
  };
  const jobsAt = lines.findIndex((l, i) => isNode[i] && indentOf(l) === 0 && key('jobs').test(l));
  if (jobsAt === -1) throw new Error('no top-level jobs:');
  const jobAt = child(jobsAt, job);
  if (jobAt === -1) throw new Error(`no job ${job}`);
  const stepsAt = child(jobAt, 'steps');
  if (stepsAt === -1) throw new Error(`job ${job} has no steps:`);
  // A compact sequence may sit at the indent of `steps:` itself.
  let end = stepsAt + 1;
  while (end < lines.length && !(isNode[end] && (indentOf(lines[end]) < indentOf(lines[stepsAt]) || (indentOf(lines[end]) === indentOf(lines[stepsAt]) && !ITEM.test(lines[end].trimStart()))))) end += 1;
  const firstItem = next(stepsAt + 1, end);
  if (firstItem === -1) return [];
  const itemIndent = indentOf(lines[firstItem]);
  if (!ITEM.test(lines[firstItem].trimStart())) throw new Error(`job ${job}: steps: is not a block sequence`);
  const isItem = (i) => isNode[i] && indentOf(lines[i]) === itemIndent && ITEM.test(lines[i].trimStart());
  const steps = [];
  for (let i = firstItem; i < end; i += 1) {
    if (isNode[i] && indentOf(lines[i]) < itemIndent) break;
    if (!isItem(i)) continue;
    let j = i + 1;
    while (j < end && !isItem(j) && !(isNode[j] && indentOf(lines[j]) < itemIndent)) j += 1;
    // The step's mapping: what follows `- ` on its line, else the lines below.
    const inline = /^(\s*-\s+)(?=\S)(?!#)/.exec(lines[i]);
    const below = next(i + 1, j);
    const fieldIndent = inline ? inline[1].length : below === -1 ? -1 : indentOf(lines[below]);
    const block = [inline ? ' '.repeat(fieldIndent) + lines[i].slice(fieldIndent) : '', ...lines.slice(i + 1, j)].filter((_, k) => k === 0 || isNode[i + k]);
    const field = (name) => block.map((b) => new RegExp(`^\\s{${fieldIndent}}${escape(name)}:\\s*(.+?)\\s*$`).exec(b)?.[1]).find(Boolean) ?? null;
    const above = lines[i - 1] ?? '';
    const comment = above.trim().startsWith('#') && !isNode[i - 1] && indentOf(above) === itemIndent ? above.trim() : null;
    steps.push({
      line: i + 1,
      name: field('name') ?? field('uses') ?? field('run') ?? `step at line ${i + 1}`,
      warrant: comment && WARRANT.test(comment) ? comment : null,
      canFail: field('continue-on-error') !== 'true',
    });
  }
  return steps;
}

// The references of a warrant: `{ refs: [{ kind, ... }], problems }`.
export function parseWarrant(text) {
  const m = WARRANT.exec(text);
  if (!m) return { refs: [], purpose: null, problems: ['not "# Warrant: <references> — <purpose>"'] };
  const refs = [];
  const problems = [];
  for (const part of m[1].split(';').map((s) => s.trim()).filter(Boolean)) {
    let r;
    if ((r = /^(DEL-\d{2}-\d{2})((?:\s+AC-\d{3})+)$/.exec(part))) refs.push({ kind: 'criterion', deliverable: r[1], ids: r[2].trim().split(/\s+/) });
    else if ((r = /^(IF-\d{2})$/.exec(part))) refs.push({ kind: 'interface', id: r[1] });
    else if ((r = /^structure:\s*(.+)$/.exec(part))) refs.push({ kind: 'structure', rule: r[1].trim() });
    else if ((r = /^defect:\s*([^#\s]+)(?:#(.+))?$/.exec(part))) refs.push({ kind: 'defect', path: r[1], text: r[2]?.trim() ?? null });
    else problems.push(`"${part}" is not a reference (DEL-nn-nn AC-nnn, IF-nn, structure: <rule>, defect: <path>)`);
  }
  if (refs.length === 0 && problems.length === 0) problems.push('names no reference');
  return { refs, purpose: m[2], problems };
}

function readOrNull(file) {
  try {
    return fs.readFileSync(file, 'utf8');
  } catch {
    return null;
  }
}

// Why a reference does not resolve at `root`, or null when it does.
export function unresolved(ref, root) {
  if (ref.kind === 'criterion') {
    const pkg = `PKG-${ref.deliverable.slice(4, 6)}`;
    const scope = `execution/${pkg}/${ref.deliverable}/ScopeOfWork.md`;
    const text = readOrNull(path.join(root, scope));
    if (text === null) return `${ref.deliverable}: ${scope} does not exist`;
    const missing = ref.ids.filter((id) => !text.includes(`**${id}**`));
    return missing.length ? `${ref.deliverable}: ${missing.join(', ')} not in ${scope}` : null;
  }
  const structureText = readOrNull(path.join(root, STRUCTURE_PATH)) ?? '';
  if (ref.kind === 'interface') {
    const { structure } = parseStructure(structureText);
    const row = structure.interfaces.find((f) => f.id === ref.id);
    if (!row) return `${ref.id}: not in the Interface Register of ${STRUCTURE_PATH}`;
    const header = splitRow(structureText.split('\n').find((l) => /^\|\s*InterfaceID\s*\|/.test(l)) ?? '') ?? [];
    const cells = splitRow(structureText.split('\n')[row.line - 1]) ?? [];
    const mustHold = cells[header.indexOf('MustHold')] ?? '';
    return mustHold && mustHold !== '-' ? null : `${ref.id}: has no MustHold`;
  }
  if (ref.kind === 'structure') {
    const defined = structureText.includes(`*${ref.rule}.*`) || structureText.split('\n').some((l) => l.trim() === `### ${ref.rule}`);
    return defined ? null : `structure: "${ref.rule}" is not a rule ${STRUCTURE_PATH} defines (as *${ref.rule}.* or ### ${ref.rule})`;
  }
  if (ref.kind === 'defect') {
    const outside = (from, to) => {
      const rel = path.relative(from, to);
      return rel === '' || rel === '..' || rel.startsWith(`..${path.sep}`) || path.isAbsolute(rel);
    };
    const notHere = `defect: ${ref.path} is not a file of the repository`;
    const file = path.resolve(root, ref.path);
    if (path.isAbsolute(ref.path) || outside(root, file)) return notHere;
    let real;
    try {
      real = fs.realpathSync(file);
    } catch {
      return `defect: ${ref.path} does not exist`;
    }
    // A symlink inside the repository may still lead out of it.
    if (outside(fs.realpathSync(root), real)) return notHere;
    const text = readOrNull(real);
    if (text === null) return `defect: ${ref.path} does not exist`;
    return ref.text && !text.includes(ref.text) ? `defect: ${ref.path} does not hold "${ref.text}"` : null;
  }
  return 'unknown reference';
}

export function checkWarrants({ root = process.cwd(), workflow = '.github/workflows/checks.yml', job = 'harness' }) {
  const text = readOrNull(path.join(root, workflow));
  if (text === null) return { ok: false, steps: [], problems: [`${workflow} does not exist`] };
  const steps = jobSteps(text, job);
  const problems = [];
  if (steps.length === 0) problems.push(`${workflow}: job ${job} has no steps`);
  for (const step of steps) {
    const at = `${workflow}:${step.line} "${step.name}"`;
    if (!step.canFail) continue;
    if (!step.warrant) {
      problems.push(`${at}: no purpose warrant on the line above it`);
      continue;
    }
    const parsed = parseWarrant(step.warrant);
    for (const p of parsed.problems) problems.push(`${at}: ${p}`);
    for (const ref of parsed.refs) {
      const why = unresolved(ref, root);
      if (why) problems.push(`${at}: ${why}`);
    }
  }
  return { ok: problems.length === 0, steps, problems };
}

function main(argv) {
  const opts = { root: process.cwd() };
  for (let i = 0; i < argv.length; i += 1) {
    const key = { '--root': 'root', '--workflow': 'workflow', '--job': 'job' }[argv[i]];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = argv[i + 1];
      i += 1;
    } else {
      console.error(`warrant-check: unknown argument ${argv[i]}\nusage: warrant-check.mjs [--root <dir>] [--workflow <file>] [--job <id>]`);
      process.exit(2);
    }
  }
  opts.root = path.resolve(opts.root);
  let result;
  try {
    result = checkWarrants(opts);
  } catch (err) {
    console.error(`warrant-check: ${err.message}`);
    process.exit(2);
  }
  if (!result.ok) {
    console.error('warrant-check failed:');
    for (const p of result.problems) console.error(`  - ${p}`);
    process.exit(1);
  }
  const warranted = result.steps.filter((s) => s.canFail).length;
  console.log(`warrant-check: ok (${result.steps.length} steps of ${opts.job ?? 'harness'}, ${warranted} that can fail, each with a warrant that resolves)`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
