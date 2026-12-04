// Whether `harness` still runs an attacked step (DEL-01-03 AC-002): a step
// switched off in checks.yml, or one whose command no longer runs or can no
// longer fail, holds nothing however its script behaves when run directly.

import { jobSteps, structuralLines } from './warrant-check.mjs';

const indentOf = (line) => line.length - line.trimStart().length;
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const BLOCK = /^[|>](?:[1-9][+-]?|[+-][1-9]?)?\s*(?:#.*)?$/;

// A plain or quoted scalar without its trailing comment or quotes.
function scalar(raw) {
  const v = raw.trim();
  const q = /^(['"])(.*)\1$/.exec(v);
  if (q) return q[2];
  return v.replace(/\s+#.*$/, '').trim();
}

// The fields of every step of `job`: `[{ line, fields: Map<key, value> }]`,
// a block scalar's value being its lines, dedented.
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
    const fields = new Map();
    for (let i = at; i < end; i += 1) {
      if (!isNode[i]) continue;
      const l = i === at ? ' '.repeat(fieldIndent) + lines[i].slice(fieldIndent) : lines[i];
      if (indentOf(l) !== fieldIndent) continue;
      const m = /^([A-Za-z][\w-]*):(?:\s+(.*))?$/.exec(l.trim());
      if (!m) continue;
      const raw = m[2] ?? '';
      if (!BLOCK.test(raw.trim())) {
        fields.set(m[1], scalar(raw));
        continue;
      }
      const body = [];
      for (let j = i + 1; j < end && (lines[j].trim() === '' || indentOf(lines[j]) > fieldIndent); j += 1) body.push(lines[j]);
      const pad = Math.min(...body.filter((b) => b.trim() !== '').map(indentOf));
      fields.set(m[1], body.map((b) => b.slice(Number.isFinite(pad) ? pad : 0)).join('\n'));
    }
    return { line, fields };
  });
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

// Whether `harness` in `text` runs step `step` by `wiring`
// (`{ command, args?, dir? }`): `{ ok, evidence }` or `{ ok: false, reason }`.
export function wired(text, step, wiring) {
  const no = (why) => ({ ok: false, reason: `harness step ${step} ${why}` });
  let steps;
  try {
    steps = stepFields(text);
  } catch (err) {
    return no(`cannot be read: ${err.message}`);
  }
  const named = steps.filter((s) => s.fields.get('name') === step);
  if (named.length !== 1) return no(named.length === 0 ? 'is missing' : `is named ${named.length} times`);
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
  return { ok: true, evidence: `harness runs ${[wiring.command, ...(wiring.args ?? [])].join(' ')}` };
}
