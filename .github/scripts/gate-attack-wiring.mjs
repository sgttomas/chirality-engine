// Whether its job in checks.yml still runs an attacked step: a step or job
// switched off there, a job that cannot fail the workflow, or a step whose
// command no longer runs or can no longer fail, holds nothing however its
// script behaves when run directly.

import { jobSteps, structuralLines } from './warrant-check.mjs';
import { indentOf, mappingEntries, mappingFields } from './yaml-fields.mjs';

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The fields of every step of `job`: `[{ line, fields: Map<key, value> }]`.
export function stepFields(text, job = 'harness') {
  const lines = text.split('\n');
  const isNode = structuralLines(lines);
  return jobSteps(text, job).map(({ line }) => {
    const at = line - 1;
    const itemIndent = indentOf(lines[at]);
    let end = at + 1;
    while (end < lines.length && !(isNode[end] && indentOf(lines[end]) <= itemIndent)) end += 1;
    const first = /^(\s*-\s+)/.exec(lines[at]);
    const fieldIndent = first && lines[at].trim() !== '-' ? first[1].length : indentOf(lines.slice(at + 1, end).find((l, k) => isNode[at + 1 + k]) ?? '');
    // The item's own line reads as a field once its `- ` is blanked.
    const item = ' '.repeat(fieldIndent) + lines[at].slice(fieldIndent);
    return { line, fields: mappingFields(lines.with(at, item), isNode, at, end, fieldIndent) };
  });
}

// The fields of `job` itself (`if`, `needs`, ...): `Map<key, value>`. The
// top level and `jobs:` are read whole, so a job given twice, or a line there
// that is no entry, is an error.
export function jobFields(text, job) {
  const lines = text.split('\n');
  const isNode = structuralLines(lines);
  // The lines of the mapping opened at `at`, and its fields' indent.
  const block = (at) => {
    let end = at + 1;
    while (end < lines.length && !(isNode[end] && indentOf(lines[end]) <= indentOf(lines[at]))) end += 1;
    const first = lines.slice(at + 1, end).findIndex((l, k) => isNode[at + 1 + k]);
    return { end, indent: first === -1 ? -1 : indentOf(lines[at + 1 + first]) };
  };
  const jobsAt = mappingEntries(lines, isNode, 0, lines.length, 0).find((e) => e.key === 'jobs')?.line;
  if (jobsAt === undefined) throw new Error('no top-level jobs:');
  const jobs = block(jobsAt);
  const jobAt = mappingEntries(lines, isNode, jobsAt + 1, jobs.end, jobs.indent).find((e) => e.key === job)?.line;
  if (jobAt === undefined) throw new Error(`no job ${job}`);
  const body = block(jobAt);
  return mappingFields(lines, isNode, jobAt + 1, body.end, body.indent);
}

// The lines a shell runs: no blank or comment line, `\` continuations joined.
export function activeLines(body) {
  const out = [];
  let carry = '';
  for (const raw of body.split('\n')) {
    const l = raw.trim();
    if (!carry && (l === '' || l.startsWith('#'))) continue;
    if (l.endsWith('\\')) {
      carry += `${l.slice(0, -1).trim()} `;
      continue;
    }
    out.push((carry + l).trim());
    carry = '';
  }
  if (carry) out.push(carry.trim());
  return out;
}

const FALSY = /^(?:false|0|null|''|""|'false'|"false"|!\s*true|!\s*1)$/i;
const CONTEXT = /\b(?:steps|github|env|needs|inputs|vars|matrix|runner|job)\.|\b(?:success|always)\(\)/;

// Why a step's `if:` keeps it from running, or null.
export function disabledBy(condition) {
  if (condition === undefined) return null;
  const c = condition.replace(/^\$\{\{([\s\S]*)\}\}$/, '$1').trim();
  if (c === '' || /^true$/i.test(c)) return c === '' ? `if: is empty` : null;
  for (const part of c.split('&&')) {
    const p = part.trim().replace(/^\((.*)\)$/, '$1').trim();
    if (FALSY.test(p)) return `if: ${condition}`;
  }
  if (/\b(?:failure|cancelled)\(\)/.test(c)) return `if: ${condition} runs it only after a failure`;
  if (!CONTEXT.test(c)) return `if: ${condition} is a constant`;
  return null;
}

// Whether job `wiring.job` (`harness` when not given) in `text` runs step
// `step` by `wiring` (`{ job?, command, args?, dir? }`): `{ ok, evidence }` or
// `{ ok: false, reason }`.
export function wired(text, step, wiring) {
  const job = wiring.job ?? 'harness';
  const no = (why) => ({ ok: false, reason: `${job} step ${step} ${why}` });
  let steps;
  let jobOff;
  let jobCoe;
  try {
    steps = stepFields(text, job);
    const jf = jobFields(text, job);
    jobOff = disabledBy(jf.get('if'));
    jobCoe = jf.get('continue-on-error');
  } catch (err) {
    return no(`cannot be read: ${err.message}`);
  }
  const named = steps.filter((s) => s.fields.get('name') === step);
  if (named.length !== 1) return no(named.length === 0 ? 'is missing' : `is named ${named.length} times`);
  if (jobOff) return no(`is disabled: its job's ${jobOff}`);
  if (jobCoe !== undefined && jobCoe !== 'false') return no(`cannot fail the workflow: its job's continue-on-error: ${jobCoe}`);
  const f = named[0].fields;
  const off = disabledBy(f.get('if'));
  if (off) return no(`is disabled: ${off}`);
  const coe = f.get('continue-on-error');
  if (coe !== undefined && coe !== 'false') return no(`cannot fail: continue-on-error: ${coe}`);
  if (wiring.dir && f.get('working-directory') !== wiring.dir) return no(`does not run in ${wiring.dir}`);
  if (!f.has('run')) return no('runs no command');
  const run = activeLines(f.get('run'));
  const cmd = new RegExp(`^(?:[A-Za-z_]\\w*=\\S*\\s+)*${escape(wiring.command)}(?:\\s|$)`);
  const at = run.findIndex((l) => cmd.test(l) && (wiring.args ?? []).every((a) => l.includes(a)));
  if (at === -1) return no(`does not run ${[wiring.command, ...(wiring.args ?? [])].join(' ')}`);
  const neutral = run.find((l) => l.includes('||')) ?? run.find((l) => /\bset\s+(?:\+\w*e|\+o\s+(?:errexit|pipefail))\b/.test(l));
  if (neutral) return no(`cannot fail: ${neutral}`);
  const early = run.slice(0, at).find((l) => /(?:^|[;&|\s])(?:exit|return)\b/.test(l));
  if (early) return no(`stops before its command: ${early}`);
  const line = run[at];
  if (/(?:^|[^&])&\s*$/.test(line)) return no(`runs its command in the background: ${line}`);
  if (/(?:^|[^|])\|(?!\|)/.test(line) && f.get('shell') !== 'bash') return no(`pipes its command without shell: bash, so its failure is lost: ${line}`);
  return { ok: true, evidence: `${job} runs ${[wiring.command, ...(wiring.args ?? [])].join(' ')}` };
}
