// Cases for gate-del0102.test.mjs on the gate's hardening: diff-scoped
// mutation in two stages, local coverage in harness's order, and a main run
// that failed or was cancelled reported and disarming. `ctx` gives the
// scratch repository, its base commit and `change` (a commit on the base).

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { describe, test } from 'node:test';
import { FORWARD_METADATA, REPO, SYNTHETIC_WORKSPACE, WORKSPACE, ownerOf, reach, read, runScript, sh, stubCargo, manifestFixture, write } from './gate-test-repo.mjs';
import { bindingsCrate, workspaceAt } from './gate-route.mjs';
import { exactName, mutationPlan } from './diff-mutants.mjs';
import { featureDifferences, featureSets, parseFeatureSets } from './cargo-features.mjs';
import { jobFields, stepFields } from './gate-attack-wiring.mjs';
import { rustArgs } from './thin-path.mjs';

// A stand-in `cargo`. `cargo mutants` reports the outcomes `plan.mutants`
// gives its test packages (joined by spaces), narrowed to the names its
// `--re` match, and exits as 27.1.0 would (a timeout outranking a miss)
// unless `plan.exit` names its code;
// `cargo tree` prints what `plan.tree` gives its `-p` packages.
function stubMutants(plan) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stub-mutants-'));
  write(dir, 'plan.json', JSON.stringify(plan));
  const script = `#!/usr/bin/env node
const fs = require('fs');
const path = require('path');
${FORWARD_METADATA}
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(path.join(dir, 'log.txt'))}, JSON.stringify(args) + '\\n');
const values = (flag) => args.flatMap((a, i) => (a === flag ? [args[i + 1]] : []));
const plan = JSON.parse(fs.readFileSync(${JSON.stringify(path.join(dir, 'plan.json'))}, 'utf8'));
if (args[0] === 'tree') {
  process.stdout.write((plan.tree ?? {})[values('-p').join(' ')] ?? '');
  process.exit(0);
}
if (Number(values('--jobs')[0]) > 1) {
  for (const key of ['CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET_DIR', 'CARGO_BUILD_BUILD_DIR']) {
    if (process.env[key] && path.isAbsolute(process.env[key])) throw Error('workers share ' + key);
  }
}
const res = values('--re').map((r) => new RegExp(r));
const key = values('--test-package').join(' ');
const got = (plan.mutants ?? {})[key] ?? {};
const out = path.join(values('--output')[0], 'mutants.out');
fs.mkdirSync(out, { recursive: true });
const count = {};
for (const o of ['caught', 'missed', 'timeout', 'unviable']) {
  const names = (got[o] ?? []).filter((n) => res.length === 0 || res.some((r) => r.test(n)));
  count[o] = names.length;
  fs.writeFileSync(path.join(out, o + '.txt'), names.map((n) => n + '\\n').join(''));
}
process.exit((plan.exit ?? {})[key] ?? (count.timeout > 0 ? 3 : count.missed > 0 ? 2 : 0));
`;
  write(dir, 'cargo', script);
  fs.chmodSync(path.join(dir, 'cargo'), 0o755);
  const calls = () => (fs.existsSync(path.join(dir, 'log.txt')) ? read(dir, 'log.txt').trim().split('\n').map((l) => JSON.parse(l)) : []);
  return { env: { PATH: `${dir}${path.delimiter}${process.env.PATH}` }, calls, done: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

export function hardeningCases(ctx) {
  describe('REQ-005 each mutant runs against its own crate first, then its survivors against the crates that depend on it', () => {
    const ANCHOR = 'crates/anchor/src/supervisor.rs';
    const TAURI = 'crates/tauri/src/lib.rs';
    const name = (file, n, what) => `${file}:${n}:5: replace two_stage_probe -> Option<&[u8]> with ${what}`;
    const [A1, A2, A3, A4, A5] = [1, 2, 3, 4, 5].map((n) => name(ANCHOR, n, `Some(${n})`));
    const T1 = name(TAURI, 9, 'None');
    const probe = '\npub(crate) fn two_stage_probe(x: u32) -> u32 {\n    x + 1\n}\n';
    const flag = (call, f) => call.flatMap((a, i) => (a === f ? [call[i + 1]] : []));
    const own = ownerOf(ANCHOR);
    const below = reach(ANCHOR).filter((n) => n !== own);
    const mutants = (plan) => ({ mutants: plan });
    const run = (plan, extra = [], env = {}) => {
      const head = ctx.change({ [ANCHOR]: probe, [TAURI]: probe });
      const cargo = stubMutants(plan);
      const r = runScript('diff-mutants.mjs', ['--base', ctx.base(), '--head', head, '--root', ctx.repo(), ...extra], REPO, { ...cargo.env, ...env });
      const calls = cargo.calls();
      cargo.done();
      return { ...r, calls, runs: calls.filter((c) => c[0] === 'mutants') };
    };

    test('the plan: one run per crate, its dependents for the survivors; explicit packages make one run', () => {
      const ws = workspaceAt(manifestFixture(SYNTHETIC_WORKSPACE));
      const files = ['crates/app/src/main.rs', 'crates/core/src/a.rs', 'crates/core/src/b.rs', 'crates/install/src/lib.rs'];
      assert.deepEqual(mutationPlan(ws, files), [
        { crate: 'core', files: ['crates/core/src/a.rs', 'crates/core/src/b.rs'], own: ['core'], dependents: ['adapters', 'install', 'mcp', 'app'] },
        { crate: 'install', files: ['crates/install/src/lib.rs'], own: ['install'], dependents: ['app'] },
        { crate: 'app', files: ['crates/app/src/main.rs'], own: ['app'], dependents: [] },
      ]);
      assert.deepEqual(mutationPlan(ws, files, ['core', 'app']), [{ crate: null, files, own: ['core', 'app'], dependents: [] }]);
      assert.ok(new RegExp(exactName(A1)).test(A1) && !new RegExp(exactName(A1)).test(A2));
    });

    test('a mutant its own crate misses fails only when every dependent crate misses it too', () => {
      assert.ok(below.length > 0, `${own} has dependents`);
      const r = run(mutants({
        [own]: { caught: [A1], missed: [A2, A3, A4], timeout: [A5] },
        [below.join(' ')]: { caught: [A1, A2], missed: [A3], unviable: [A4] },
        [ownerOf(TAURI)]: { caught: [T1] },
      }));
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.match(r.stdout, /^diff-mutants: 3 caught, 1 missed, 1 timed out, 1 unviable in /m);
      assert.deepEqual(r.stdout.split('\n').filter((l) => l.startsWith('missed: ')), [`missed: ${A3}`]);
      assert.match(r.stdout, new RegExp(`^  ${own}: 3 survived its own tests; then 1 caught, 0 timed out, 1 unviable with ${below.join(', ')}$`, 'm'));
      assert.deepEqual(r.runs.map((c) => [flag(c, '--test-package'), flag(c, '--re')]), [
        [[own], []],
        [below, [A2, A3, A4].map(exactName)],
        [[ownerOf(TAURI)], []],
      ]);
      assert.ok(r.runs.every((c) => flag(c, '--in-diff').length === 1));
      assert.deepEqual(r.calls.filter((c) => c[0] === 'tree').map((c) => flag(c, '-p')), [[own, ...below], [own], below], 'the features of each stage and of all, before the first run');
    });

    test('parallel workers build in their own trees even with shared Cargo paths in the environment', () => {
      const shared = path.join(ctx.repo(), 'shared-target');
      const r = run(mutants({ [own]: { missed: [A1] }, [below.join(' ')]: { caught: [A1] } }),
        ['--jobs', '3', '--skip-baseline', '--timeout', '300'],
        { CARGO_TARGET_DIR: shared, CARGO_BUILD_TARGET_DIR: shared, CARGO_BUILD_BUILD_DIR: shared });
      assert.equal(r.status, 0, r.stdout + r.stderr);
      assert.equal(r.runs.length, 3);
      for (const call of r.runs) {
        assert.deepEqual(flag(call, '--jobs'), ['3']);
        assert.deepEqual(flag(call, '--timeout'), ['300']);
        assert.deepEqual(flag(call, '--minimum-test-timeout'), []);
      }
    });

    test('a dependent suite gets at least the main timeout even with a short owning-crate baseline', () => {
      const plan = mutants({ [own]: { missed: [A1] }, [below.join(' ')]: { caught: [A1] } });
      const local = run(plan, ['--jobs', '2']);
      assert.equal(local.status, 0, local.stdout + local.stderr);
      assert.deepEqual(local.runs.map((c) => flag(c, '--minimum-test-timeout')), [[], ['300'], []]);
      const explicit = run(plan, ['--timeout', '180']);
      assert.equal(explicit.status, 0, explicit.stdout + explicit.stderr);
      assert.ok(explicit.runs.every((c) => !c.includes('--minimum-test-timeout') && flag(c, '--timeout')[0] === '180'));
    });

    test('downstream caught, timed out and unviable are counted apart', () => {
      const r = run(mutants({ [own]: { missed: [A2, A3, A4] }, [below.join(' ')]: { caught: [A2], timeout: [A3], unviable: [A4] } }));
      assert.equal(r.status, 0, r.stdout + r.stderr);
      assert.match(r.stdout, /^diff-mutants: 1 caught, 0 missed, 1 timed out, 1 unviable in /m);
      assert.match(r.stdout, new RegExp(`^  ${own}: 3 survived its own tests; then 1 caught, 1 timed out, 1 unviable with `, 'm'));
    });

    test('a mutant a dependent crate catches passes; nothing its own crate catches runs again', () => {
      const r = run(mutants({ [own]: { caught: [A1], missed: [A2] }, [below.join(' ')]: { caught: [A2] } }));
      assert.equal(r.status, 0, r.stdout + r.stderr);
      assert.match(r.stdout, /^diff-mutants: 2 caught, 0 missed, /m);
      const all = run(mutants({ [own]: { caught: [A1, A2] } }));
      assert.equal(all.status, 0, all.stdout + all.stderr);
      assert.deepEqual(all.runs.map((c) => flag(c, '--test-package')), [[own], [ownerOf(TAURI)]]);
    });

    test('a crate whose stages build a workspace crate with other features runs once against all its test packages', () => {
      const at = (features) => `${own} v0.1.0 (/w/crates/anchor)|${features}\ntypenum v1.0.0|a\n`;
      const tree = { [[own, ...below].join(' ')]: at('extra'), [own]: at(''), [below.join(' ')]: at('extra') };
      const r = run({ tree, mutants: { [[own, ...below].join(' ')]: { caught: [A1], missed: [A2] }, [ownerOf(TAURI)]: { caught: [T1] } } });
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.deepEqual(r.runs.map((c) => [flag(c, '--test-package'), flag(c, '--re')]), [[[own, ...below], []], [[ownerOf(TAURI)], []]]);
      assert.deepEqual(r.runs.map((c) => flag(c, '--minimum-test-timeout')), [['300'], []]);
      assert.match(r.stdout, new RegExp(`^  ${own}: tested once with ${below.join(', ')}, as alone it builds ${own} with other features$`, 'm'));
      assert.match(r.stdout, new RegExp(`^missed: ${exactName(A2).slice(1, -1)}$`, 'm'));
    });

    test('a third-party crate built with other features leaves the stages as they are', () => {
      const tree = { [[own, ...below].join(' ')]: 'typenum v1.0.0|a,b\n', [own]: 'typenum v1.0.0|a\n', [below.join(' ')]: 'typenum v1.0.0|a,b\n' };
      const r = run({ tree, mutants: { [own]: { caught: [A1] }, [ownerOf(TAURI)]: { caught: [T1] } } });
      assert.equal(r.status, 0, r.stdout + r.stderr);
      assert.deepEqual(r.runs.map((c) => flag(c, '--test-package')), [[own], [ownerOf(TAURI)]]);
    });

    test('an own run exiting 3 with a timeout and a miss passes its survivor on to the dependents', () => {
      for (const [later, status] of [[{ caught: [A2] }, 0], [{ missed: [A2] }, 1]]) {
        const r = run({ mutants: { [own]: { caught: [A1], missed: [A2], timeout: [A5] }, [below.join(' ')]: later, [ownerOf(TAURI)]: { caught: [T1] } }, exit: { [own]: 3 } });
        assert.equal(r.status, status, r.stdout + r.stderr);
        assert.deepEqual(r.runs.map((c) => flag(c, '--re')), [[], [exactName(A2)], []]);
        assert.deepEqual(r.stdout.split('\n').filter((l) => l.startsWith('missed: ')), status === 1 ? [`missed: ${A2}`] : []);
      }
    });

    test('an exit its outcome files do not bear out fails the run', () => {
      const exits = [
        [{ caught: [A1] }, 2, 'exited 2 but listed 0 missed and 0 timed out'],
        [{ missed: [A2], timeout: [A5] }, 2, 'exited 2 but listed 1 missed and 1 timed out'],
        [{ missed: [A2] }, 0, 'exited 0 but listed 1 missed and 0 timed out'],
        [{ timeout: [A5] }, 0, 'exited 0 but listed 0 missed and 1 timed out'],
        [{ missed: [A2] }, 3, 'exited 3 but listed 1 missed and 0 timed out'],
      ];
      for (const [plan, said] of exits.map(([got, code, said]) => [{ mutants: { [own]: got }, exit: { [own]: code } }, said])) {
        const r = run(plan);
        assert.equal(r.status, 2, r.stdout + r.stderr);
        assert.match(r.stderr, new RegExp(said));
      }
    });

    test('a survivor the dependents\' run does not examine fails the run', () => {
      const r = run(mutants({ [own]: { missed: [A2, A3] }, [below.join(' ')]: { caught: [A2] } }));
      assert.equal(r.status, 2, r.stdout + r.stderr);
      assert.match(r.stderr, new RegExp(`did not examine: ${exactName(A3).slice(1, -1)}`));
    });

    test('explicit --rust-packages run every mutant once against them', () => {
      const r = run(mutants({ [`${own} ${ownerOf(TAURI)}`]: { caught: [A1, T1], missed: [A2] } }), ['--rust-packages', `${own} ${ownerOf(TAURI)}`]);
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.deepEqual(r.calls.map((c) => [c[0], flag(c, '--test-package'), flag(c, '--re')]), [['mutants', [own, ownerOf(TAURI)], []]]);
      assert.match(r.stdout, new RegExp(`^missed: ${exactName(A2).slice(1, -1)}$`, 'm'));
    });
  });

  describe('REQ-005 the features Cargo builds each crate with, as its resolver reports them', () => {
    test('read from cargo tree, each build of a package kept', () => {
      const sets = parseFeatureSets('own v0.1.0 (/w/a)|extra,default\nserde v1.0.0|std\nserde v1.0.0|derive,std (*)\n[dev-dependencies]\nown v0.1.0 (/w/a)|default,extra (*)\n');
      assert.deepEqual([...sets], [['own v0.1.0 (/w/a)', ['default,extra']], ['serde v1.0.0', ['derive,std', 'std']]]);
      const whole = parseFeatureSets('own v0.1.0 (/w/a)|default,extra\nserde v1.0.0|derive,std\n');
      assert.deepEqual(featureDifferences(sets, whole, new Set(['own'])), []);
      assert.deepEqual(featureDifferences(parseFeatureSets('own v0.1.0 (/w/a)|default\n'), whole, new Set(['own'])), ['own']);
    });

    test('a dependent that turns on a feature of the crate it depends on changes how that crate is built', { skip: spawnSync('cargo', ['--version']).status !== 0 && 'cargo is not installed' }, () => {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cargo-features-'));
      try {
        const make = (enable) => {
          write(dir, 'Cargo.toml', '[workspace]\nresolver = "3"\nmembers = ["own", "dep"]\n');
          write(dir, 'own/Cargo.toml', '[package]\nname = "own"\nversion = "0.1.0"\nedition = "2024"\n\n[features]\nextra = []\n');
          write(dir, 'own/src/lib.rs', '');
          write(dir, 'dep/Cargo.toml', `[package]\nname = "dep"\nversion = "0.1.0"\nedition = "2024"\n\n[dev-dependencies]\nown = { path = "../own"${enable ? ', features = ["extra"]' : ''} }\n`);
          write(dir, 'dep/src/lib.rs', '');
          assert.equal(spawnSync('cargo', ['generate-lockfile', '--offline', '--quiet'], { cwd: dir }).status, 0);
          const names = new Set(['own', 'dep']);
          return featureDifferences(featureSets(dir, ['own']), featureSets(dir, ['own', 'dep']), names);
        };
        assert.deepEqual(make(true), ['own']);
        assert.deepEqual(make(false), []);
      } finally {
        fs.rmSync(dir, { recursive: true, force: true });
      }
    });
  });

  // A GitHub expression of `needs.*.result`, `github.*`, `always()`, `==`,
  // `&&`, `||` and parentheses, evaluated.
  function evaluate(expression, values) {
    const js = expression
      .replace(/always\(\)/g, 'true')
      .replace(/needs\.(\w+)\.result/g, (_, job) => JSON.stringify(values[job]))
      .replace(/github\.event_name/g, JSON.stringify(values.event))
      .replace(/github\.ref/g, JSON.stringify(values.ref))
      .replace(/'([^']*)'/g, '"$1"')
      .replace(/==/g, '===');
    assert.match(js, /^(?:\s|"[\w/]*"|true|===|&&|\|\||[()])+$/, js);
    return new Function(`return ${js};`)();
  }

  describe('REQ-007 a main run that fails or is cancelled is reported and disarms', () => {
    const checks = read(REPO, '.github/workflows/checks.yml');
    const RESULTS = ['success', 'failure', 'cancelled', 'skipped'];

    test('report-main-failure runs when harness or mutation failed or was cancelled on a push to main', () => {
      const cond = jobFields(checks, 'report-main-failure').get('if');
      for (const harness of RESULTS) {
        for (const mutation of RESULTS) {
          const bad = [harness, mutation].some((r) => r === 'failure' || r === 'cancelled');
          assert.equal(evaluate(cond, { harness, mutation, event: 'push', ref: 'refs/heads/main' }), bad, `${harness} ${mutation}`);
          assert.equal(evaluate(cond, { harness, mutation, event: 'pull_request', ref: 'refs/heads/main' }), false);
        }
      }
    });

    test('its issue names the job and its result', () => {
      const body = stepFields(checks, 'report-main-failure')[0].fields.get('run');
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'report-main-'));
      write(dir, 'gh', `#!/bin/sh\nprintf '%s\\0' "$@" >> "${dir}/log"\nprintf '\\001' >> "${dir}/log"\nif [ "$1 $2" = "issue list" ]; then echo '[]'; fi\n`);
      write(dir, 'jq', '#!/bin/sh\ncat > /dev/null\n');
      for (const f of ['gh', 'jq']) fs.chmodSync(path.join(dir, f), 0o755);
      const report = (HARNESS_RESULT, MUTATION_RESULT) => {
        fs.rmSync(path.join(dir, 'log'), { force: true });
        const env = { ...process.env, PATH: `${dir}${path.delimiter}${process.env.PATH}`, HARNESS_RESULT, MUTATION_RESULT, GITHUB_SERVER_URL: 'https://github.example', GITHUB_REPOSITORY: 'owner/repo', GITHUB_RUN_ID: '7', GITHUB_SHA: 'abcdef0123456789abcdef0123456789abcdef01', GH_TOKEN: 't' };
        const r = spawnSync('bash', ['-c', body], { env, encoding: 'utf8' });
        assert.equal(r.status, 0, r.stderr);
        const create = read(dir, 'log').split('\x01').map((l) => l.split('\0').filter(Boolean)).find((a) => a[0] === 'issue' && a[1] === 'create');
        const at = (f) => create[create.indexOf(f) + 1];
        return { title: at('--title'), body: at('--body') };
      };
      try {
        let r = report('success', 'cancelled');
        assert.equal(r.title, 'Main failure: checks (mutation) at abcdef0');
        assert.match(r.body, /^Workflow \*\*checks\*\* \(`mutation`\) was cancelled \(timed out or stopped\) on `main`\.$/m);
        assert.match(r.body, /^- Job result: `cancelled`$/m);
        r = report('cancelled', 'skipped');
        assert.equal(r.title, 'Main failure: checks (harness) at abcdef0');
        assert.match(r.body, /^- Job result: `cancelled`$/m);
        r = report('failure', 'skipped');
        assert.match(r.body, /^Workflow \*\*checks\*\* \(`harness`\) failed on `main`\.$/m);
        assert.match(report('success', 'failure').body, /\(`mutation`\) failed on `main`[\s\S]*- Job result: `failure`/);
      } finally {
        fs.rmSync(dir, { recursive: true, force: true });
      }
    });

    test('disarm runs on a main run of checks or nightly that failed, timed out, was cancelled or did not start', () => {
      const disarm = read(REPO, '.github/workflows/disarm-on-main-failure.yml');
      const cond = jobFields(disarm, 'disarm').get('if');
      const list = /contains\(fromJSON\('(\[[^']*\])'\), github\.event\.workflow_run\.conclusion\)/.exec(cond);
      assert.ok(list, cond);
      assert.deepEqual(JSON.parse(list[1]).sort(), ['cancelled', 'failure', 'startup_failure', 'timed_out']);
      assert.match(cond, /github\.event\.workflow_run\.event != 'pull_request'/);
      for (const wf of ['checks.yml', 'nightly.yml']) {
        assert.match(read(REPO, `.github/workflows/${wf}`), /cancel-in-progress: (?:false|\$\{\{ github\.event_name == 'pull_request' \}\})\n/, `${wf} never cancels a main run for a newer one`);
      }
    });
  });

  describe('REQ-004 local coverage runs in the order harness runs it', () => {
    const run = (head, extra = []) => {
      const cargo = stubCargo();
      const r = runScript('local-coverage.mjs', ['--base', ctx.base(), '--head', head, '--root', ctx.repo(), ...extra], REPO, cargo.env);
      const calls = cargo.calls();
      cargo.done();
      return { ...r, calls };
    };

    test('a change with no Rust route measures nothing', () => {
      const r = run(ctx.change({ 'docs/embedding.md': '\n' }));
      assert.equal(r.status, 0, r.stderr);
      assert.match(r.stdout, /^local-coverage: route doc runs no Rust coverage$/m);
      assert.deepEqual(r.calls, []);
    });

    test('instrumented from a clean workspace: tests, bindings when the change reaches their crate, then the thin path with the same packages', () => {
      const file = 'crates/engine/src/marker.rs';
      const r = run(ctx.change({ [file]: '\n' }));
      const p = reach(file).flatMap((n) => ['-p', n]);
      assert.deepEqual(r.calls, [
        ['llvm-cov', 'show-env', '--sh'],
        ['llvm-cov', 'clean', '--workspace'],
        ['test', '--locked', '--tests', ...p],
        ...(reach(file).includes(bindingsCrate(WORKSPACE)) ? [['test', '--locked', '--tests', ...p, 'export_bindings']] : []),
        rustArgs(reach(file)),
      ]);
      assert.equal(r.status, 2, 'a stand-in cargo writes no thin-path data');
      assert.match(r.stderr, /^local-coverage: thin path exited 1$/m);
    });

    test('a failing cargo llvm-cov show-env stops it before anything is built', () => {
      const head = ctx.change({ 'crates/engine/src/marker.rs': '\n' });
      const cargo = stubCargo({ out: 'no llvm-tools\n', status: 1 });
      const r = runScript('local-coverage.mjs', ['--base', ctx.base(), '--head', head, '--root', ctx.repo()], REPO, cargo.env);
      const calls = cargo.calls();
      cargo.done();
      assert.equal(r.status, 2, r.stdout + r.stderr);
      assert.match(r.stderr, /^local-coverage: cargo llvm-cov show-env exited 1/m);
      assert.deepEqual(calls, [['llvm-cov', 'show-env', '--sh']]);
    });

    test('builds without incremental compilation, as harness does', () => {
      const head = ctx.change({ 'crates/engine/src/marker.rs': '\n' });
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stub-cargo-env-'));
      write(dir, 'cargo', `#!/usr/bin/env node\n${FORWARD_METADATA}\nrequire('fs').appendFileSync(${JSON.stringify(path.join(dir, 'log'))}, JSON.stringify([process.argv[2], process.env.CARGO_INCREMENTAL, process.env.CARGO_TERM_COLOR]) + '\\n');\n`);
      fs.chmodSync(path.join(dir, 'cargo'), 0o755);
      try {
        runScript('local-coverage.mjs', ['--base', ctx.base(), '--head', head, '--root', ctx.repo()], REPO, { PATH: `${dir}${path.delimiter}${process.env.PATH}`, CARGO_INCREMENTAL: '1' });
        const seen = read(dir, 'log').trim().split('\n').map((l) => JSON.parse(l));
        assert.ok(seen.length >= 3, JSON.stringify(seen));
        for (const [cmd, incremental, color] of seen) assert.deepEqual([incremental, color], ['0', 'never'], cmd);
      } finally {
        fs.rmSync(dir, { recursive: true, force: true });
      }
    });

    test('the head must be the checked-out commit, with no tracked file changed', () => {
      const head = ctx.change({ 'crates/engine/src/marker.rs': '\n' });
      write(ctx.repo(), 'crates/engine/src/marker.rs', `${read(ctx.repo(), 'crates/engine/src/marker.rs')}\n`);
      let r = run(head);
      sh(ctx.repo(), ['checkout', '-q', '--', 'crates/engine/src/marker.rs']);
      assert.equal(r.status, 2);
      assert.match(r.stderr, /tracked files differ from the head/);
      sh(ctx.repo(), ['checkout', '-q', '--detach', ctx.base()]);
      r = run(head);
      assert.equal(r.status, 2);
      assert.match(r.stderr, /is not the checked-out commit/);
    });
  });
}
