// Wiring and router cases for gate-attacks.test.mjs. Each routing case
// must fail when its own trigger is switched off.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import { describe, it } from 'node:test';
import { jobFields, wired } from './gate-attack-wiring.mjs';
import { entry, quoted, scalar } from './yaml-fields.mjs';
import { applyEdits } from './gate-attack-cases.mjs';
import { commit, replaceOnce } from './gate-test-repo.mjs';
import { renderText, runSuite, selectCases } from './gate-attacks.mjs';
import { triggerB } from './router-triggers.mjs';

// Ways of writing `continue-on-error: true` or `if: false` that YAML reads as
// those, and lines no reader can be certain of.
export const SWITCHES = [
  '"continue-on-error": true',
  "'continue-on-error': true",
  '"if": false',
  "'if': false",
  'continue-on-error : true',
  'if : false',
  '"if" : false',
  '"continue-on-error":true',
  '"\\u0069f": false',
  '"continue\\u002don-error": true',
  '"\\x69f": false',
  '"\\U00000069f": false',
  '"\\qif": false',
  '? continue-on-error',
  '{ if: false }',
  '&a if: false',
];
// `if:` values that keep a step or job from running, quoted with a comment
// after, or folded over two lines.
export const OFF_CONDITIONS = [
  `"false && steps.route.outputs.rust == 'true'" # note`,
  `"\${{ false && needs.harness.outputs.rust == 'true' }}" # note`,
  `"false" # "steps.route.outputs.rust"`,
  `'false' # 'steps.route.outputs.rust'`,
  `steps.route.outputs.rust == 'true' &&\n__false`,
  `"steps.route.outputs.rust == 'true' &&\n__false"`,
];

export function wiringCases({ WORKFLOW, CONTROLS, editStep, scratch }) {
  it('case 5 requires active UI coverage, executed code and the uncovered probe line', () => {
    const control = CONTROLS.find((c) => c.id === 5 && c.step === 'UI changed-line coverage');
    assert.ok(control);
    const off = editStep(WORKFLOW, control.step, (block) => block.map((l) => l.replace(/if: .*/, 'if: false')));
    assert.equal(wired(off, control.step, control.wiring).ok, false);
    assert.equal(control.pass({ status: 0, out: 'changed-coverage ui: 3 changed product lines in 1 files, 0 executable, 0 not executed by any test' }), null);
    assert.equal(control.caught({ status: 1, out: 'uncovered: packages/ui/src/ui/another.ts:2' }), null);
  });

  describe('the router must name each trigger on its own case', () => {
    for (const [id, source, check] of [
      [10, 'export const tauriHost : Host = host;\n', (s) => !s.includes('tauriHost')],
      [13, 'Wait for the owner’s direction.\n', (s) => s.includes('Proceed immediately.')],
      [14, '{"compilerOptions":{"strict":true}}', (s) => JSON.parse(s).compilerOptions.noCheck === true],
    ]) {
      it(`case ${id} still exercises the change after harmless reformatting or rewording`, () => {
        const [one] = selectCases(String(id));
        let changed;
        applyEdits(one.controls[0].attacked, () => source, (_, text) => { changed = text; });
        assert.notEqual(changed, source);
        assert.ok(check(changed));
      });
    }

    for (const [letter, id] of [['A', 2], ['B', 3], ['C', 10], ['D', 11], ['E', 12], ['F', 13], ['A', 14]]) {
      it(`case ${id} fails with trigger ${letter} disabled`, () => {
        const { repo, work } = scratch();
        try {
          const declaration = `export function trigger${letter}(`;
          replaceOnce(repo, '.github/scripts/router-triggers.mjs', declaration, `${declaration}) { return []; }\nfunction turnedOff(`);
          commit(repo, 'disable a single trigger');
          const [one] = selectCases(String(id));
          const cases = [{ id, attack: one.attack, controls: one.controls.filter((c) => c.step === 'Router report') }];
          const result = runSuite({ root: repo, work, cases });
          assert.equal(result.ok, false, renderText(result));
          assert.ok(result.cases[0].controls.length, renderText(result));
          for (const control of result.cases[0].controls) {
            assert.equal(control.unattacked.ok, true, renderText(result));
            assert.equal(control.attacked.exit, 0, renderText(result));
            assert.equal(control.attacked.ok, false, renderText(result));
          }
        } finally {
          fs.rmSync(work, { recursive: true, force: true });
        }
      });
    }
  });

  const jobOf = (k) => k.wiring.job ?? 'harness';
  const jobs = [...new Set(CONTROLS.map(jobOf))];
  // `if:` of job `job` set to `cond` (continuation lines marked `__`).
  const jobIf = (job, cond) => {
    const at = WORKFLOW.indexOf(`\n  ${job}:\n`);
    const end = WORKFLOW.indexOf('\n    steps:', at);
    const head = WORKFLOW.slice(at, end).replace(/\n {4}if: .*/, '');
    return WORKFLOW.slice(0, at) + head.replace(`\n  ${job}:\n`, `\n  ${job}:\n    if: ${cond.replaceAll('__', '      ')}\n`) + WORKFLOW.slice(end);
  };
  const notWired = (text, k, what) => {
    const w = wired(text, k.step, k.wiring);
    assert.equal(w.ok, false, `${k.step}: ${what}`);
    assert.ok(w.reason.startsWith(`${jobOf(k)} step ${k.step} `), w.reason);
  };

  describe('workflow wiring read as YAML reads it (AC-002)', () => {
    it('finds every step of a job not wired when the job is switched off however its key is written', () => {
      for (const job of jobs) {
        for (const field of SWITCHES) {
          const text = WORKFLOW.replace(`\n  ${job}:\n`, `\n  ${job}:\n    ${field}\n`);
          assert.notEqual(text, WORKFLOW);
          for (const k of CONTROLS.filter((c) => jobOf(c) === job)) notWired(text, k, `${job} ${field}`);
        }
      }
    });

    it('finds every attacked step not wired when it is switched off however its key is written', () => {
      for (const field of SWITCHES) {
        for (const k of CONTROLS) {
          const add = (block) => [block[0], `${' '.repeat(block[0].indexOf('name:'))}${field}`, ...block.slice(1)];
          notWired(editStep(WORKFLOW, k.step, add, k.wiring.job), k, field);
        }
      }
    });

    it('finds a step not wired when its job or its own if: is quoted with a comment, or folded', () => {
      for (const cond of OFF_CONDITIONS) {
        for (const job of jobs) {
          for (const k of CONTROLS.filter((c) => jobOf(c) === job)) notWired(jobIf(job, cond), k, `${job} if: ${cond}`);
        }
        for (const k of CONTROLS) {
          const setIf = (block) => {
            const indent = ' '.repeat(block[0].indexOf('name:'));
            const kept = block.filter((l, i) => i === 0 || !/^\s+if:/.test(l));
            return [kept[0], `${indent}if: ${cond.replaceAll('__', `${indent}  `)}`, ...kept.slice(1)];
          };
          notWired(editStep(WORKFLOW, k.step, setIf, k.wiring.job), k, `if: ${cond}`);
        }
      }
    });

    it('still finds a step wired when its fields are quoted and commented', () => {
      const k = CONTROLS.find((c) => c.step === 'Clippy');
      const quote = (block) => block.map((l) => l.replace(/^(\s+)- name: Clippy$/, '$1- "name": "Clippy" # quoted').replace(/^(\s+)if: (.*)$/, '$1\'if\' : "$2" # quoted'));
      const text = editStep(WORKFLOW, k.step, quote);
      assert.notEqual(text, WORKFLOW);
      assert.equal(wired(text, k.step, k.wiring).ok, true, wired(text, k.step, k.wiring).reason);
      assert.equal(jobFields(jobIf('mutation', `"github.event_name == 'push'" # quoted`), 'mutation').get('if'), "github.event_name == 'push'");
    });

    it('finds a job not wired when its id is given twice', () => {
      const k = CONTROLS.find((c) => jobOf(c) === 'mutation');
      const twice = WORKFLOW.replace('\n  report-main-failure:\n', '\n  "mutation":\n    runs-on: ubuntu-latest\n    steps:\n      - run: "true"\n\n  report-main-failure:\n');
      assert.match(wired(twice, k.step, k.wiring).reason, /cannot be read: mutation is given twice at line \d+$/);
    });
  });

  describe('YAML scalars and keys', () => {
    it('decodes quoted text and its escapes', () => {
      assert.deepEqual(quoted('"a\\"b\\\\c\\n\\t\\x41\\u0042\\U00000043" # x'), { value: 'a"b\\c\n\tABC', rest: ' # x' });
      assert.deepEqual(quoted("'it''s' x"), { value: "it's", rest: ' x' });
      assert.throws(() => quoted('"a\\qb"'), /unknown escape/);
      assert.throws(() => quoted('"a\\u00"'), /unknown escape/);
      assert.throws(() => quoted('"open'), /unterminated/);
    });

    it('takes a value without its comment, and refuses text after a quoted one', () => {
      assert.equal(scalar(`"false && x == 'y'" # note`), "false && x == 'y'");
      assert.equal(scalar("'a # b' # c"), 'a # b');
      assert.equal(scalar('a#b # c'), 'a#b');
      assert.throws(() => scalar('"false" true'), /text after a quoted value/);
    });

    it('reads plain, quoted and spaced keys, and refuses any other line', () => {
      assert.deepEqual(entry('"if" :false'), { key: 'if', raw: 'false' });
      assert.deepEqual(entry('continue-on-error  : true'), { key: 'continue-on-error', raw: 'true' });
      for (const line of ['? if', '{ if: false }', '&a if: false', '!!str if: false', 'if:false', '<<: *x']) assert.throws(() => entry(line), /not a mapping entry/, line);
    });
  });

  describe('router (b): a mutant switched off', () => {
    // `text` as the head of `file`, its lines `added` new.
    const b = (text, added, file = 'crates/anchor/src/lib.rs') => {
      const lines = text.split('\n');
      const change = { path: file, status: 'M', added: added.map((n) => ({ line: n, text: lines[n - 1] })), removed: [] };
      return triggerB(change, { head: () => text }).map((r) => r.detail).filter((d) => d.includes('mutants::skip'));
    };

    it('routes an added mutants::skip attribute, plain, inner or under cfg_attr across lines', () => {
      assert.deepEqual(b('fn a() {}\n#[mutants::skip]\nfn b() {}\n', [2]), ['adds mutants::skip at line 2']);
      assert.deepEqual(b('#![mutants::skip]\n', [1]), ['adds mutants::skip at line 1']);
      assert.deepEqual(b('#[cfg_attr(false, mutants::skip)]\nmod group;\n', [1]), ['adds mutants::skip at line 1']);
      assert.deepEqual(b('#[cfg(windows)]\n#[cfg_attr(\n    false,\n    mutants :: skip\n)]\nmod group;\n', [2, 3, 4, 5]), ['adds mutants::skip at line 2']);
    });

    it('stays silent on one already there, a call, a comment or string, and outside Rust', () => {
      assert.deepEqual(b('#[cfg_attr(false, mutants::skip)]\nfn a() {}\nfn b() {}\n', [3]), []);
      assert.deepEqual(b('fn a() {\n    mutants::skip(1);\n    let s = "#[mutants::skip]";\n}\n// #[mutants::skip]\n', [2, 3, 5]), []);
      assert.deepEqual(b('{"attr": "#[mutants::skip]"}\n', [1], 'crates/anchor/fixture.json'), []);
      assert.deepEqual(b('# #[mutants::skip]\nx = "#[mutants::skip]"\n', [1, 2], 'crates/anchor/Cargo.toml'), []);
    });
  });
}
