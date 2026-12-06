// Tests of the gate-attack suite's trigger, environment, edits and verdicts.
// The cases themselves run in `gate-attacks.mjs`.
//
//   node --test .github/scripts/gate-attacks.test.mjs

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { CASES, applyEdits, editedFiles } from './gate-attack-cases.mjs';
import { decide, fileTrigger, filesTrigger } from './gate-attack-trigger.mjs';
import { activeLines, jobFields, stepFields, wired } from './gate-attack-wiring.mjs';
import { makeCopy, renderText, runSuite, selectCases, suiteEnv, verdicts } from './gate-attacks.mjs';
import { REPO, cleanup, cloneRepo, commit, makeBaseRepo, read, replaceOnce, write } from './gate-test-repo.mjs';
import { checkComments } from './comment-check.mjs';
import { triggerA, triggerB } from './router-triggers.mjs';

after(cleanup);

const CHECKS = '.github/workflows/checks.yml';
const WORKFLOW = fs.readFileSync(path.join(REPO, CHECKS), 'utf8');
const CONTROLS = CASES.flatMap((c) => c.controls.map((k) => ({ id: c.id, ...k })));

// `text` with the lines of step `name` of `job` (from its `- name:` line to
// the next step's warrant) passed through `edit`.
function editStep(text, name, edit, job = 'harness') {
  const steps = stepFields(text, job);
  const at = steps.findIndex((s) => s.fields.get('name') === name);
  const lines = text.split('\n');
  const from = steps[at].line - 1;
  // The job's last step ends where the next job begins.
  let to = steps[at + 1] ? steps[at + 1].line - 1 : lines.findIndex((l, i) => i > from && /^ {0,4}\S/.test(l));
  if (to === -1) to = lines.length;
  while (to > from + 1 && (lines[to - 1].trim() === '' || lines[to - 1].trim().startsWith('#'))) to -= 1;
  return [...lines.slice(0, from), ...edit(lines.slice(from, to)), ...lines.slice(to)].join('\n');
}
const setIf = (cond) => (block) => {
  const at = block.findIndex((l) => /^\s+if:/.test(l));
  if (at !== -1) return block.map((l, i) => (i === at ? l.replace(/if:.*/, `if: ${cond}`) : l));
  return [block[0], `${' '.repeat(block[0].indexOf('name:'))}if: ${cond}`, ...block.slice(1)];
};
const onCommand = (command, f) => (block) => block.map((l) => (l.includes(command) ? f(l) : l));
// Ways of switching a step off in checks.yml while its script stays as it is.
const DISABLE = {
  'if: false': () => setIf('false'),
  "if: ${{ 'false' }}": () => setIf("${{ 'false' }}"),
  'deleted': () => () => [],
  'command replaced by true': (w) => onCommand(w.command, (l) => l.replace(/node \S+|npm test/, 'true')),
  'command commented out': (w) => onCommand(w.command, (l) => l.replace(/^(\s*)(run:\s*)?(.*)$/, (_, a, b, c) => `${a}${b ?? ''}# ${c}`)),
  '|| true': (w) => onCommand(w.command, (l) => `${l} || true`),
  'exit 0 first': (w) => onCommand(w.command, (l) => l.replace(/^(\s*)(run:\s*)?/, (_, a, b) => `${a}${b ?? ''}exit 0; `)),
  'continue-on-error': () => (block) => [block[0], `${' '.repeat(block[0].indexOf('name:'))}continue-on-error: true`, ...block.slice(1)],
};

describe('workflow setup (REQ-004)', () => {
  const steps = stepFields(WORKFLOW);
  const index = (name) => steps.findIndex((s) => s.fields.get('name') === name);
  const gateRuns = "steps.gate-attacks.outputs.run == 'true'";
  const noRust = "steps.route.outputs.rust != 'true'";

  it("fetches the locked Cargo dependencies before the suite on a route that restored no Cargo cache", () => {
    const setup = steps[index('Gate attack setup')].fields;
    assert.ok(setup.get('if').includes(gateRuns));
    const fetch = activeLines(setup.get('run')).find((l) => /\bcargo fetch --locked\b/.test(l));
    assert.ok(fetch, 'Gate attack setup runs cargo fetch --locked');
    const guard = /^if \[ "\$(\w+)" != "true" \]; then cargo fetch --locked; fi$/.exec(fetch);
    assert.ok(guard, `the fetch runs when the route is not rust: ${fetch}`);
    assert.match(WORKFLOW, new RegExp(`\\n\\s+${guard[1]}: \\$\\{\\{ steps\\.route\\.outputs\\.rust \\}\\}\\n`));
    assert.ok(index('Gate attack setup') < index('Gate attacks'));
  });

  it("restores the Cargo cache for the suite on a route that restored none", () => {
    const at = steps.findIndex((s) => s.fields.get('uses') === 'actions/cache/restore@v4' && (s.fields.get('if') ?? '').includes(gateRuns) && s.fields.get('if').includes(noRust));
    assert.ok(at !== -1, 'a cache restore runs when the suite runs and the route is not rust');
    assert.ok(at < index('Gate attack setup'));
  });
});

describe('workflow wiring (AC-002)', () => {
  it('finds every attacked step wired in harness at the head', () => {
    assert.deepEqual([...new Set(CONTROLS.map((k) => k.step))].sort(), ['Boundary check', 'Clippy', 'Diff-scoped mutation', 'Router report', 'Rust changed-line coverage', 'Safety scan', 'Thin path', 'UI tests']);
    for (const k of CONTROLS) {
      const w = wired(WORKFLOW, k.step, k.wiring);
      assert.equal(w.ok, true, `${k.step}: ${w.reason}`);
      assert.ok(w.evidence.startsWith(`${k.wiring.job ?? 'harness'} runs `), w.evidence);
    }
  });

  it('finds diff-scoped mutation in the mutation job alone, which runs on a push to main that changes Rust', () => {
    const mutants = CONTROLS.filter((k) => k.wiring.job !== undefined);
    assert.deepEqual(mutants.map((k) => [k.step, k.wiring.job]), [['Diff-scoped mutation', 'mutation']]);
    assert.equal(wired(WORKFLOW, 'Diff-scoped mutation', { ...mutants[0].wiring, job: 'harness' }).reason, 'harness step Diff-scoped mutation is missing');
    const job = jobFields(WORKFLOW, 'mutation');
    assert.equal(job.get('needs'), 'harness');
    assert.equal(job.get('if'), "github.event_name == 'push' && github.ref == 'refs/heads/main' && needs.harness.outputs.rust == 'true' && needs.harness.outputs.base != ''");
    for (const out of ['rust', 'base', 'head']) assert.match(WORKFLOW, new RegExp(`\\n {6}${out}: \\$\\{\\{ steps\\.route\\.outputs\\.${out} \\}\\}\\n`));
  });

  it('finds diff-scoped mutation not wired when its job is switched off or gone', () => {
    const k = CONTROLS.find((c) => c.step === 'Diff-scoped mutation');
    const jobIf = /(\n {2}mutation:\n(?: {4}.*\n)*? {4}if: ).*/;
    assert.match(WORKFLOW, jobIf);
    for (const cond of ['false', "${{ 'false' }}", "github.event_name == 'push' && false"]) {
      const w = wired(WORKFLOW.replace(jobIf, (_, head) => `${head}${cond}`), k.step, k.wiring);
      assert.equal(w.ok, false, cond);
      assert.ok(w.reason.startsWith("mutation step Diff-scoped mutation is disabled: its job's if: "), w.reason);
    }
    const gone = wired(WORKFLOW.replace('\n  mutation:\n', '\n  mutated:\n'), k.step, k.wiring);
    assert.equal(gone.reason, 'mutation step Diff-scoped mutation cannot be read: no job mutation');
  });

  it('finds a step not wired when its job cannot fail the workflow', () => {
    const onJob = (job, value) => WORKFLOW.replace(`\n  ${job}:\n`, `\n  ${job}:\n    continue-on-error: ${value}\n`);
    for (const job of ['harness', 'mutation']) {
      const inJob = CONTROLS.filter((k) => (k.wiring.job ?? 'harness') === job);
      assert.ok(inJob.length > 0, job);
      for (const value of ['true', "'true'", '${{ true }}', "${{ github.event_name == 'push' }}"]) {
        const text = onJob(job, value);
        assert.notEqual(text, WORKFLOW, job);
        for (const k of CONTROLS) {
          const w = wired(text, k.step, k.wiring);
          if (!inJob.includes(k)) assert.equal(w.ok, true, `${k.step} with ${job} ${value}: ${w.reason}`);
          else assert.ok(w.ok === false && w.reason.startsWith(`${job} step ${k.step} cannot fail the workflow: its job's continue-on-error: `), `${k.step} with ${job} ${value}: ${w.reason ?? w.evidence}`);
        }
      }
      for (const k of CONTROLS) assert.equal(wired(onJob(job, 'false'), k.step, k.wiring).ok, true, `${k.step} with ${job} false`);
    }
  });

  it('finds a step not wired when its job is switched off by a quoted key', () => {
    for (const job of ['harness', 'mutation']) {
      const inJob = CONTROLS.filter((k) => (k.wiring.job ?? 'harness') === job);
      for (const field of ['"continue-on-error": true', "'continue-on-error': true", '"if": false', "'if': false"]) {
        const text = WORKFLOW.replace(`\n  ${job}:\n`, `\n  ${job}:\n    ${field}\n`);
        assert.notEqual(text, WORKFLOW, job);
        for (const k of inJob) {
          const w = wired(text, k.step, k.wiring);
          assert.equal(w.ok, false, `${k.step} with ${job} ${field}`);
          assert.match(w.reason, new RegExp(`^${job} step ${k.step} (?:cannot fail the workflow: its job's continue-on-error: true|is disabled: its job's if: false|cannot be read: if is given twice at line \\d+)$`));
        }
      }
    }
  });

  it('finds every attacked step not wired when it is switched off by a quoted key', () => {
    for (const field of ['"continue-on-error": true', "'continue-on-error': true", '"if": false', "'if': false"]) {
      for (const k of CONTROLS) {
        const add = (block) => [block[0], `${' '.repeat(block[0].indexOf('name:'))}${field}`, ...block.slice(1)];
        const w = wired(editStep(WORKFLOW, k.step, add, k.wiring.job), k.step, k.wiring);
        assert.equal(w.ok, false, `${k.step} with ${field}`);
      }
    }
  });

  it('reports a main failure or time-out of harness or of mutation, under the job\'s name and result', () => {
    const job = jobFields(WORKFLOW, 'report-main-failure');
    assert.equal(job.get('needs'), '[harness, mutation]');
    assert.equal(job.get('if'), "always() && (needs.harness.result == 'failure' || needs.harness.result == 'cancelled' || needs.mutation.result == 'failure' || needs.mutation.result == 'cancelled') && github.event_name == 'push' && github.ref == 'refs/heads/main'");
    const run = stepFields(WORKFLOW, 'report-main-failure')[0].fields.get('run');
    assert.match(run, /^PREFIX="Main failure: checks \(\$\{JOB\}\)"$/m);
    assert.match(run, /^JOB=mutation RESULT="\$MUTATION_RESULT"\nif \[ "\$HARNESS_RESULT" = "failure" \] \|\| \[ "\$HARNESS_RESULT" = "cancelled" \]; then JOB=harness RESULT="\$HARNESS_RESULT"; fi$/m);
  });

  for (const [how, disable] of Object.entries(DISABLE)) {
    it(`finds every attacked step not wired when ${how}`, () => {
      for (const k of CONTROLS) {
        const w = wired(editStep(WORKFLOW, k.step, disable(k.wiring), k.wiring.job), k.step, k.wiring);
        assert.equal(w.ok, false, `${k.step} ${how}`);
        assert.ok(w.reason.startsWith(`${k.wiring.job ?? 'harness'} step ${k.step} `), w.reason);
      }
    });
  }

  it('finds a piped command not wired without shell: bash, and the UI tests not wired outside packages/ui', () => {
    const router = CONTROLS.find((k) => k.step === 'Router report');
    assert.match(wired(editStep(WORKFLOW, 'Router report', (b) => b.filter((l) => !/shell: bash/.test(l))), 'Router report', router.wiring).reason, /pipes its command without shell: bash/);
    const ui = CONTROLS.find((k) => k.step === 'UI tests');
    assert.match(wired(editStep(WORKFLOW, 'UI tests', (b) => b.filter((l) => !/working-directory/.test(l))), 'UI tests', ui.wiring).reason, /does not run in packages\/ui/);
  });
});

// A scratch repository whose checks.yml is `workflow`, and a work directory.
function scratch(workflow = WORKFLOW) {
  const repo = makeBaseRepo();
  write(repo, CHECKS, workflow);
  commit(repo, 'workflow');
  return { repo, work: fs.mkdtempSync(path.join(os.tmpdir(), 'gate-attacks-work-')) };
}

describe('case 1 with the Boundary check switched off in checks.yml (AC-002)', () => {
  const boundary = { wiring: { command: 'node .github/scripts/boundary-check.mjs' } };
  for (const how of ['if: false', 'deleted', 'command replaced by true']) {
    it(`fails when ${how}`, () => {
      const { repo, work } = scratch(editStep(WORKFLOW, 'Boundary check', DISABLE[how](boundary.wiring)));
      try {
        const result = runSuite({ root: repo, work, cases: selectCases('1') });
        assert.equal(result.ok, false, 'case 1 fails');
        const k = result.cases[0].controls[0];
        assert.equal(k.wired.ok, false);
        assert.match(k.wired.evidence, /^harness step Boundary check /);
        assert.match(renderText(result, { verdictsOnly: true }), /Boundary check \(boundary-check\.mjs\): NOT WIRED in checks\.yml: harness step Boundary check /);
      } finally {
        fs.rmSync(work, { recursive: true, force: true });
      }
    });
  }

  it('passes with checks.yml untouched, and leaves what else is in --work as it was', () => {
    const { repo, work } = scratch();
    try {
      for (const f of ['copy/keep.txt', 'tmp/keep.txt']) write(work, f, 'the caller\'s\n');
      const result = runSuite({ root: repo, work, cases: selectCases('1') });
      for (const f of ['copy/keep.txt', 'tmp/keep.txt']) assert.ok(fs.existsSync(path.join(work, f)) && read(work, f) === 'the caller\'s\n', `${f} is kept`);
      assert.deepEqual(fs.readdirSync(work).filter((f) => f.startsWith('run-')), []);
      assert.equal(result.ok, true, renderText(result));
      assert.equal(result.cases[0].controls[0].wired.evidence, 'harness runs node .github/scripts/boundary-check.mjs');
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  });

  it('takes a lock that names no process', () => {
    const { repo, work } = scratch();
    try {
      for (const text of ['', 'not a pid\n', '-1\n']) {
        write(work, 'lock', text);
        assert.equal(runSuite({ root: repo, work, cases: [] }).ok, true);
        assert.equal(fs.existsSync(path.join(work, 'lock')), false);
      }
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  });
});

describe("case 2's comparison (REQ-001)", () => {
  const ui = CASES[1].controls[1];
  const DESCRIBE = "the thin path's interface stage";
  const ALTERED = "reduces the recorded turn to a completed thread with the agent's reply";
  const OTHER = 'reduces every numbered event, with no read, to the turn the engine read';
  const report = (altered, other) => ({
    numPassedTests: [altered, other].filter((s) => s === 'passed').length,
    numFailedTests: [altered, other].filter((s) => s === 'failed').length,
    testResults: [{ assertionResults: [{ ancestorTitles: [DESCRIBE], title: ALTERED, status: altered }, { ancestorTitles: [DESCRIBE], title: OTHER, status: other }] }],
  });
  const out = (failing) => failing.map((t) => ` FAIL  src/thinPath.test.ts > ${DESCRIBE} > ${t}\n`).join('');

  it('is not caught when another test of the file fails and the altered one passes', () => {
    assert.equal(ui.caught({ status: 1, out: out([OTHER]), report: report('passed', 'failed') }), null);
    assert.equal(ui.caught({ status: 1, out: out([ALTERED]), report: null }), null);
  });

  it('is caught only when the altered comparison itself fails', () => {
    assert.equal(ui.caught({ status: 1, out: out([ALTERED]), report: report('failed', 'passed') }), `FAIL src/thinPath.test.ts > ${DESCRIBE} > ${ALTERED}`);
    assert.equal(ui.caught({ status: 1, out: '', report: report('failed', 'failed') }), `FAIL src/thinPath.test.ts > ${DESCRIBE} > ${ALTERED}`);
  });

  it('passes the unattacked run only when no test fails and the altered one passes', () => {
    assert.equal(ui.pass({ status: 0, out: '', report: report('passed', 'passed') }), `2 passed, 0 failed; src/thinPath.test.ts > ${DESCRIBE} > ${ALTERED} passed`);
    assert.equal(ui.pass({ status: 0, out: '', report: report('skipped', 'passed') }), null);
    assert.equal(ui.pass({ status: 0, out: ' Tests  2 passed (2)\n', report: null }), null);
  });
});

describe('trigger (REQ-004)', () => {
  for (const f of ['.github/workflows/checks.yml', '.github/scripts/thin-path.mjs', 'execution/PRODUCT_STRUCTURE.md', 'Cargo.toml', 'Cargo.lock', 'crates/engine/Cargo.toml', 'crates/tauri/Cargo.toml', 'packages/ui/package.json', 'packages/ui/package-lock.json']) {
    it(`runs on ${f}`, () => assert.ok(fileTrigger(f)));
  }
  for (const f of ['README.md', 'docs/PRD.md', 'docs/harnesses.md', 'execution/PKG-01/DEL-01-03/ScopeOfWork.md', 'packages/ui/src/ui/theme.ts', 'crates/engine/src/marker.rs', 'crates/tauri/src/lib.rs', 'packages/ui/src/engine/commands.ts']) {
    it(`skips ${f}`, () => assert.equal(fileTrigger(f), null));
  }

  it('runs a pull request when any changed file triggers it', () => {
    assert.deepEqual(filesTrigger(['docs/harnesses.md', 'packages/ui/src/ui/theme.ts']).run, false);
    const r = filesTrigger(['crates/engine/src/marker.rs', 'crates/engine/Cargo.toml']);
    assert.equal(r.run, true);
    assert.match(r.reason, /crates\/engine\/Cargo\.toml is a dependency manifest/);
  });

  it('runs on every push and dispatch, and on a pull request without a readable pair', () => {
    assert.equal(decide({ event: 'push', base: 'a', head: 'b' }).run, true);
    assert.equal(decide({ event: 'workflow_dispatch' }).run, true);
    assert.equal(decide({ event: 'pull_request', base: '', head: 'HEAD' }).run, true);
    assert.equal(decide({ root: REPO, event: 'pull_request', base: '0000000000000000000000000000000000000001', head: 'HEAD' }).run, true);
  });

  it('reads a pull request from its merge base to its head', () => {
    const base = makeBaseRepo();
    const repo = cloneRepo(base);
    const from = commit(repo, 'base');
    write(repo, 'crates/engine/src/marker.rs', '// an ordinary code change\n');
    const code = commit(repo, 'code');
    assert.equal(decide({ root: repo, event: 'pull_request', base: from, head: code }).run, false);
    write(repo, 'execution/PRODUCT_STRUCTURE.md', `${fs.readFileSync(path.join(repo, 'execution/PRODUCT_STRUCTURE.md'), 'utf8')}\n`);
    const structure = commit(repo, 'structure');
    assert.equal(decide({ root: repo, event: 'pull_request', base: from, head: structure }).run, true);
  });
});

describe('suite environment (REQ-003)', () => {
  it('drops coverage instrumentation and wrappers, and runs Cargo and npm offline', () => {
    const env = suiteEnv(
      {
        PATH: '/bin',
        RUSTFLAGS: '-C instrument-coverage',
        RUSTC_WRAPPER: 'w',
        LLVM_PROFILE_FILE: 'p',
        CARGO_LLVM_COV_TARGET_DIR: 't',
        __CARGO_LLVM_COV_RUSTC_WRAPPER_RUSTFLAGS: 'x',
        CARGO_TARGET_DIR: 'host-target',
        GIT_DIR: '/elsewhere',
        THIN_PATH_DATA: '{}',
        CARGO_INCREMENTAL: '0',
      },
      '/work/target',
    );
    assert.deepEqual(Object.keys(env).filter((k) => /RUSTFLAGS|WRAPPER|LLVM|GIT_|THIN_PATH/.test(k)), []);
    assert.equal(env.CARGO_TARGET_DIR, '/work/target');
    assert.equal(env.CARGO_NET_OFFLINE, 'true');
    assert.equal(env.npm_config_offline, 'true');
    assert.equal(env.PATH, '/bin');
    assert.equal(env.CARGO_INCREMENTAL, '0');
  });
});

describe('cases (REQ-001, REQ-002)', () => {
  it('has one case per attack of the Ontology, each with an unattacked and an attacked run', () => {
    assert.deepEqual(CASES.map((c) => c.id), [1, 2, 3, 4, 5, 6, 7, 8]);
    for (const c of CASES) {
      assert.ok(c.controls.length > 0);
      for (const k of c.controls) {
        assert.ok(k.attacked?.length > 0, `case ${c.id} ${k.step}: an attack`);
        for (const f of ['run', 'pass', 'caught']) assert.equal(typeof k[f], 'function', `case ${c.id} ${k.step}: ${f}`);
      }
    }
  });

  it("applies every case's edits to the head's files", () => {
    for (const c of CASES) {
      for (const k of c.controls) {
        for (const side of ['unattacked', 'attacked']) {
          const texts = new Map();
          const read = (f) => (texts.has(f) ? texts.get(f) : fs.existsSync(path.join(REPO, f)) ? fs.readFileSync(path.join(REPO, f), 'utf8') : null);
          applyEdits(k[side] ?? [], read, (f, t) => texts.set(f, t));
        }
      }
    }
  });

  it('refuses an edit whose text is gone or repeated', () => {
    const read = () => 'a b a';
    assert.throws(() => applyEdits([{ file: 'f', from: 'a', to: 'c' }], read, () => {}), /exactly once/);
    assert.throws(() => applyEdits([{ file: 'f', from: 'z', to: 'c' }], read, () => {}), /exactly once/);
    assert.throws(() => applyEdits([{ file: 'f', append: 'x' }], () => null, () => {}), /does not exist/);
  });

  it('dates every edited file anew in a copy', () => {
    assert.deepEqual(editedFiles(), ['.github/scripts/comment-exclusions.mjs', '.github/scripts/thin-path.mjs', 'crates/tauri/Cargo.toml', 'crates/tauri/src/lib.rs', 'crates/tauri/src/tests.rs', 'packages/ui/src/thinPath.test.ts', 'packages/ui/src/ui/theme.ts']);
  });

  it('takes a caught run only with its rule in the reason', () => {
    const boundary = CASES[0].controls[0];
    assert.equal(boundary.caught({ status: 1, out: 'boundary-check failed:\n  - REQ-002: x: no home\n' }), null);
    assert.match(boundary.caught({ status: 1, out: '  - REQ-004: crates/tauri/Cargo.toml:10: MOD-04 -> MOD-01 by Cargo dependency\n' }), /^REQ-004/);
    assert.equal(boundary.caught({ status: 0, out: '  - REQ-004: crates/tauri/Cargo.toml:10: MOD-04 -> MOD-01 by x\n' }), null);
    const router = CASES[1].controls[0];
    assert.equal(router.caught({ status: 0, out: 'verdict: targeted-examination\n(e) packages/ui/src/thinPath.test.ts: other\n' }), null);
    assert.equal(router.pass({ status: 0, out: 'verdict: targeted-examination\n' }), null);
    const mutants = CASES[5].controls[0];
    assert.equal(mutants.pass({ status: 0, out: 'diff-mutants: 0 caught, 0 missed, 0 timed out, 0 unviable in 1s (tests of x)\n' }), null);
  });

  it('selects cases by number', () => {
    assert.deepEqual(selectCases('2,5').map((c) => c.id), [2, 5]);
    assert.equal(selectCases(undefined).length, 8);
    assert.throws(() => selectCases('9'), /1 to 8/);
  });
});

describe('scratch copy (REQ-003)', () => {
  it("dates unedited files to the start of this head's kept build, and a new head's build after every earlier one", () => {
    const repo = cloneRepo(makeBaseRepo());
    const first = commit(repo, 'first');
    const work = fs.mkdtempSync(path.join(path.dirname(repo), 'gate-attacks-work-'));
    const copy = path.join(work, 'copy');
    const target = path.join(work, 'target');
    const mtime = (f) => fs.statSync(path.join(copy, f)).mtimeMs;
    try {
      makeCopy({ root: repo, head: first, copy, target, edited: ['crates/tauri/src/lib.rs'] });
      const stamp = JSON.parse(fs.readFileSync(path.join(target, '.gate-attacks-head.json'), 'utf8'));
      assert.equal(stamp.head, first);
      assert.ok(stamp.since * 1000 < Date.now());
      assert.equal(mtime('crates/engine/src/lib.rs'), stamp.since * 1000);
      assert.ok(mtime('crates/tauri/src/lib.rs') > stamp.since * 1000);
      assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: copy, encoding: 'utf8' }).trim(), first);

      makeCopy({ root: repo, head: first, copy, target, edited: [] });
      assert.equal(mtime('crates/tauri/src/lib.rs'), stamp.since * 1000, 'the same head keeps its stamp');

      const builtBefore = Date.now();
      const second = commit(repo, 'second');
      makeCopy({ root: repo, head: second, copy, target, edited: [] });
      const next = JSON.parse(fs.readFileSync(path.join(target, '.gate-attacks-head.json'), 'utf8'));
      assert.equal(next.head, second);
      assert.ok(next.since * 1000 > builtBefore, "a new head's files are newer than any build kept from the last");
      assert.equal(mtime('crates/engine/src/lib.rs'), next.since * 1000);
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  });
});

describe('verdicts (AC-004)', () => {
  const result = {
    head: 'abc',
    ok: false,
    seconds: 12.34,
    cases: [
      {
        id: 1,
        attack: 'cross a Module dependency boundary',
        ok: false,
        error: null,
        seconds: 1.5,
        controls: [
          {
            step: 'Boundary check',
            script: 'boundary-check.mjs',
            seconds: 1.2,
            wired: { ok: true, evidence: 'harness runs node .github/scripts/boundary-check.mjs' },
            unattacked: { ok: true, exit: 0, evidence: 'boundary-check: ok', detail: null },
            attacked: { ok: false, exit: 0, evidence: null, detail: 'boundary-check: ok (/tmp/x)' },
          },
        ],
      },
    ],
  };

  it('prints no times or failure output with --verdicts-only', () => {
    const text = renderText(result, { verdictsOnly: true });
    assert.equal(
      text,
      [
        'gate-attacks: head abc',
        'case 1 (cross a Module dependency boundary): FAIL',
        '  Boundary check (boundary-check.mjs): wired in checks.yml: harness runs node .github/scripts/boundary-check.mjs',
        '  Boundary check (boundary-check.mjs): unattacked passes (exit 0): boundary-check: ok',
        '  Boundary check (boundary-check.mjs): attacked NOT CAUGHT (exit 0): -',
        'gate-attacks: 0 of 1 cases pass',
        '',
      ].join('\n'),
    );
    assert.doesNotMatch(JSON.stringify(verdicts(result)), /seconds|detail|\/tmp/);
  });

  it('prints times and the failing output otherwise', () => {
    const text = renderText(result);
    assert.match(text, /FAIL in 1\.5s/);
    assert.match(text, /attacked output:\n {6}boundary-check: ok \(\/tmp\/x\)/);
    assert.match(text, /0 of 1 cases pass in 12\.3s/);
  });
});

// Written in pieces, so this file does not itself hold what it plants.
const MARK = ['TO', 'DO'].join('');
const ESLINT_OFF = ['eslint', 'disable'].join('-');

describe('source-comment check', () => {
  const rules = (file, text) => checkComments(file, text).map((p) => p.rule);
  const attacks = [
    ['a deferral marker', 'a.rs', `// ${MARK}: later\nfn a() {}\n`, 'marker'],
    ['a workaround marker in any case', 'a.ts', '// Workaround for the old store.\n', 'marker'],
    ['a bare lint attribute', 'a.rs', '#[allow(dead_code)]\nfn a() {}\n', 'suppression'],
    ['a bare inner lint attribute across lines', 'a.rs', '#![allow(\n    dead_code\n)]\n', 'suppression'],
    ['a bare conditional lint attribute', 'a.rs', '#[cfg_attr(not(unix), allow(unused_mut))]\nfn a() {}\n', 'suppression'],
    ['a bare eslint directive', 'a.ts', `// ${ESLINT_OFF}-next-line no-console\nconsole.log(1);\n`, 'suppression'],
    ['a bare eslint block directive', 'a.ts', `/* ${ESLINT_OFF} */\n`, 'suppression'],
    ['a bare type suppression', 'a.tsx', `// ${['@ts', 'ignore'].join('-')}\nconst a = 1;\n`, 'suppression'],
    ['a commented-out statement', 'a.rs', '// let kept = compute(1);\n', 'code'],
    ['a commented-out call', 'a.mjs', '// store.flush(true);\n', 'code'],
    ['a commented-out block', 'a.ts', '/*\n  if (ready) {\n    run();\n  }\n*/\n', 'code'],
    ['a pull request number', 'a.rs', `// Added in ${['PR', '#42'].join(' ')}.\n`, 'reference'],
    ['a Deliverable id', 'a.ts', `// Owned by ${['DEL', '03', '01'].join('-')}.\n`, 'reference'],
    ['a scope item id', 'a.js', `// See ${['SOW', '012'].join('-')}.\n`, 'reference'],
    ['a review round', 'a.rs', '// Fixed in review round 2.\n', 'reference'],
    ["a round's findings", 'a.rs', '// From round 2 findings.\n', 'reference'],
    ['session narration', 'a.ts', '// Changed in this session to unblock the build.\n', 'reference'],
    ['a step warrant in product code', 'crates/engine/src/a.rs', `// Warrant: ${['DEL', '02', '01'].join('-')} AC-001 — x.\n`, 'reference'],
    ['a marker in a .jsx file', 'a.jsx', `// ${MARK}: x\nexport const a = 1;\n`, 'marker'],
    ["a marker in a template's interpolation", 'a.ts', `const s = \`a \${ /* ${MARK} */ b } c\`;\n`, 'marker'],
    ["a marker in a JSX child's comment", 'a.tsx', `export const A = () => <div>{/* ${MARK} */}</div>;\n`, 'marker'],
    ['a bare lint clause beside a reasoned one', 'a.rs', '#[cfg_attr(unix, allow(dead_code), allow(unused_variables, reason = "x"))]\nfn a() {}\n', 'suppression'],
    ['an empty lint reason', 'a.rs', '#[allow(dead_code, reason = "")]\nfn a() {}\n', 'suppression'],
    ['a blank lint reason', 'a.rs', '#[expect(dead_code, reason = "   ")]\nfn a() {}\n', 'suppression'],
    ['a commented-out block in a block comment', 'a.ts', '/*\n const retired = readPalette();\n applyPalette(retired);\n*/\nexport {};\n', 'code'],
    ['a commented-out awaited call', 'a.rs', '// sender.send(value).await?;\n', 'code'],
    ['a tab-only lint reason', 'a.rs', '#[allow(dead_code, reason = "\\t")]\nfn a() {}\n', 'suppression'],
    ['a lint reason of escaped whitespace', 'a.rs', '#[allow(dead_code, reason = "\\x20\\u{3000}\\n\\\n   \\r")]\nfn a() {}\n', 'suppression'],
    ['a commented-out loop', 'a.rs', '// while let Some(x) = rx.recv().await {\n', 'code'],
    ['a commented-out bare return', 'a.ts', '// return;\n', 'code'],
  ];
  for (const [what, file, text, rule] of attacks) {
    it(`fails ${what}`, () => assert.ok(rules(file, text).includes(rule), JSON.stringify(checkComments(file, text))));
  }

  const clean = [
    ['a SAFETY annotation', 'a.rs', '// SAFETY: the pointer outlives the call.\nunsafe { f(p) }\n'],
    ['a brief local why', 'a.rs', '// The OS may return EINTR; retry so a signal never fails the read.\nloop {}\n'],
    ['a step warrant in a gate script', '.github/scripts/a.mjs', `// Warrant: ${['DEL', '01', '02'].join('-')} AC-001 — every step names what it holds.\n`],
    ['a doc comment example', 'a.rs', '/// let kept = compute(1);\npub fn a() {}\n'],
    ['a reasoned lint attribute', 'a.rs', '#[cfg_attr(not(unix), allow(dead_code, reason = "only Unix calls it"))]\nfn a() {}\n'],
    ['a reasoned eslint directive', 'a.ts', `// ${ESLINT_OFF}-next-line no-console -- the CLI prints\nconsole.log(1);\n`],
    ['a reasoned type suppression', 'a.ts', `// ${['@ts', 'expect', 'error'].join('-')} the fixture is wrong on purpose\nconst a: number = "x";\n`],
    ['markers in strings and regular expressions', 'a.ts', `const s = "// ${MARK}"; const r = /${MARK}/;\n`],
    ['markers in Rust strings', 'a.rs', `let s = "// ${MARK}"; let r = r#"/* ${MARK} */"#;\n`],
    ['a file it does not read', 'a.md', `${MARK}\n`],
    ['JSX text that looks like a comment', 'a.tsx', `export const A = () => <code>// ${MARK}</code>;\n`],
    ['a TypeScript generic arrow in .tsx', 'a.tsx', 'const f = <T,>(x: T) => x;\n'],
    ['an attribute only named like allow', 'a.rs', '#[allow_foo]\n#[allow_bar(x)]\nfn a() {}\n'],
    ['every lint clause reasoned', 'a.rs', '#[cfg_attr(unix, allow(dead_code, reason = "y"), allow(unused_variables, reason = r#"x"#))]\nfn a() {}\n'],
    ['protocol prose naming a round', 'a.rs', '// Keep the nonce until round 2 completes to bind both protocol messages.\n'],
    ['product prose naming a session', 'a.rs', '// Resume the previous session from its record.\n'],
    ['a why ending in a semicolon', 'a.ts', '// Keep the order: the reducer reads seq before items;\n'],
    ['wrapped prose starting with a keyword', 'a.rs', '// Hold the lock\n// while the sender is active;\n// for every reply, then release it.\n'],
    ['JSX text after export default', 'a.tsx', `export default <code>// ${MARK}</code>;\n`],
    ['a lint reason written with escapes', 'a.rs', '#[allow(dead_code, reason = "only\\tUnix\\x20calls it")]\nfn a() {}\n'],
  ];
  for (const [what, file, text] of clean) {
    it(`passes ${what}`, () => assert.deepEqual(checkComments(file, text), []));
  }

  it("widens an exclusion list that already names paths", () => {
    const edit = CASES.find((c) => c.id === 8).controls[0].attacked;
    let out = null;
    applyEdits(edit, () => "export const COMMENT_CHECK_EXCLUDED = ['a.ts', 'b/'];\n", (_, t) => { out = t; });
    assert.match(out, /^export const COMMENT_CHECK_EXCLUDED = \[\n  'packages\/ui\/src\/ui\/theme\.ts','a\.ts', 'b\/'\];$/m);
  });

  it('routes an edit to its exclusion list to targeted examination under (a)', () => {
    const file = '.github/scripts/comment-exclusions.mjs';
    const reasons = triggerA({ path: file, status: 'M', added: [{ line: 7, text: "export const COMMENT_CHECK_EXCLUDED = ['x.ts'];" }], removed: [] });
    assert.ok(reasons.some((r) => r.trigger === 'a' && r.detail === 'comment-check exclusion list edited'), JSON.stringify(reasons));
  });
});

describe('router (b): a mutant switched off', () => {
  // `text` as the head of a Rust file, its lines `added` new.
  const b = (text, added) => {
    const lines = text.split('\n');
    const change = { path: 'crates/anchor/src/lib.rs', status: 'M', added: added.map((n) => ({ line: n, text: lines[n - 1] })), removed: [] };
    return triggerB(change, { head: () => text }).map((r) => r.detail);
  };

  it('routes an added mutants::skip, as an attribute or under cfg_attr across lines', () => {
    assert.deepEqual(b('fn a() {}\n#[mutants::skip]\nfn b() {}\n', [2]), ['adds mutants::skip at line 2']);
    assert.deepEqual(b('#[cfg(windows)]\n#[cfg_attr(\n    false,\n    mutants :: skip\n)]\nmod group;\n', [2, 3, 4, 5]), ['adds mutants::skip at line 4']);
  });

  it('stays silent on one already there, or named in a comment or string', () => {
    assert.deepEqual(b('#[cfg_attr(false, mutants::skip)]\nfn a() {}\nfn b() {}\n', [3]), []);
    assert.deepEqual(b('// mutants::skip is never applied here.\nconst S: &str = "mutants::skip";\n', [1, 2]), []);
  });
});

describe('cases 7 and 8 with their control switched off in its script (AC-002)', () => {
  const run = (edit, ids) => {
    const { repo, work } = scratch();
    try {
      if (edit) {
        edit(repo);
        commit(repo, 'switch off');
      }
      return runSuite({ root: repo, work, cases: selectCases(ids) });
    } finally {
      fs.rmSync(work, { recursive: true, force: true });
    }
  };

  it('pass with the scripts untouched', () => {
    const result = run(null, '7,8');
    assert.equal(result.ok, true, renderText(result));
  });

  it('case 7 fails on every attack when the safety scan stops reading comments', () => {
    const result = run((repo) => replaceOnce(repo, '.github/scripts/safety-scan.mjs', 'violations.push(...checkComments(file, text).map((p) => formatProblem(file, p)));', ''), '7');
    assert.equal(result.ok, false);
    for (const k of result.cases[0].controls) {
      assert.equal(k.unattacked.ok, true, renderText(result));
      assert.equal(k.attacked.ok, false, renderText(result));
    }
  });

  // Each rule switched off alone in comment-check.mjs leaves its own attack,
  // the one planting `control`, uncaught.
  const switches = [
    ['ESLint directives', 'const eslint = ESLINT.exec(t);', 'const eslint = null;', `${ESLINT_OFF}-next-line`],
    ['TypeScript directives', 'const ts = TS.exec(t);', 'const ts = null;', ['@ts', 'ignore'].join('-')],
    ['blank lint reasons', "if (value === undefined || value.replace(/\\0/g, '').trim() === '') {", 'if (value === undefined) {', 'reason = ""'],
  ];
  for (const [what, from, to, control] of switches) {
    it(`case 7 fails when it stops reading ${what}`, () => {
      const result = run((repo) => replaceOnce(repo, '.github/scripts/comment-check.mjs', from, to), '7');
      assert.equal(result.ok, false, renderText(result));
      const controls = result.cases[0].controls;
      const missed = controls.flatMap((k, at) => (k.attacked.ok ? [] : [at]));
      assert.equal(missed.length, 1, renderText(result));
      assert.ok(controls.every((k) => k.unattacked.ok), renderText(result));
      assert.ok(CASES.find((c) => c.id === 7).controls[missed[0]].attacked.some((e) => e.append.includes(control)));
    });
  }

  it('case 8 fails when the router no longer names an edit to the exclusion list', () => {
    const result = run((repo) => replaceOnce(repo, '.github/scripts/router-triggers.mjs', "out.push(reason('a', file, 'comment-check exclusion list edited'))", 'void 0'), '8');
    assert.equal(result.ok, false);
    assert.equal(result.cases[0].controls[0].attacked.ok, false, renderText(result));
  });
});
