// Tests of the gate-attack suite's trigger, environment, edits and verdicts
// (DEL-01-03). The cases themselves run in `gate-attacks.mjs`.
//
//   node --test .github/scripts/gate-attacks.test.mjs

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { CASES, applyEdits, editedFiles } from './gate-attack-cases.mjs';
import { decide, fileTrigger, filesTrigger } from './gate-attack-trigger.mjs';
import { makeCopy, renderText, selectCases, suiteEnv, verdicts } from './gate-attacks.mjs';
import { REPO, cleanup, cloneRepo, commit, makeBaseRepo, write } from './gate-test-repo.mjs';

after(cleanup);

describe('trigger (REQ-004)', () => {
  for (const f of ['.github/workflows/checks.yml', '.github/scripts/thin-path.mjs', 'execution/PRODUCT_STRUCTURE.md', 'Cargo.toml', 'Cargo.lock', 'crates/engine/Cargo.toml', 'crates/tauri/Cargo.toml', 'packages/ui/package.json', 'packages/ui/package-lock.json']) {
    it(`runs on ${f}`, () => assert.ok(fileTrigger(f)));
  }
  for (const f of ['README.md', 'SPEC.md', 'docs/harnesses.md', 'execution/PKG-01/DEL-01-03/ScopeOfWork.md', 'packages/ui/src/ui/theme.ts', 'crates/engine/src/marker.rs', 'crates/tauri/src/lib.rs', 'packages/ui/src/engine/commands.ts']) {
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
    assert.deepEqual(CASES.map((c) => c.id), [1, 2, 3, 4, 5, 6]);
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
    assert.deepEqual(editedFiles(), ['crates/tauri/Cargo.toml', 'crates/tauri/src/lib.rs', 'crates/tauri/src/tests.rs', 'packages/ui/src/thinPath.test.ts', 'packages/ui/src/ui/theme.ts']);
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
    assert.equal(selectCases(undefined).length, 6);
    assert.throws(() => selectCases('7'), /1 to 6/);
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
