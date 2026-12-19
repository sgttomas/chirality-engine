// Self-tests of the gate scripts:
//   node --test .github/scripts/gate-del0102.test.mjs
// Routes on scratch commits, warrants, changed product lines and their
// coverage, clippy's changed lines, the thin path's verdict, and the disarm
// script against a stand-in GitHub GraphQL server.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { after, before, describe, test } from 'node:test';
import { ALL_CRATES, REPO, SCRIPTS, SYNTHETIC_WORKSPACE, WORKSPACE, cleanup, commit, makeBaseRepo, read, reach, runScript, sh, stubCargo, manifestFixture, write } from './gate-test-repo.mjs';
import { hardeningCases } from './gate-hardening-cases.mjs';
import { precutCases } from './gate-precut-cases.mjs';
import { renameCases } from './gate-rename-cases.mjs';
import { ENGINE_CRATE, bindingsCrate, classify, dependents, isDocFile, routeOf, rustPackagesFor, stepsOf, workspaceAt } from './gate-route.mjs';
import { cfgTestRanges, changedProductLines, productKind } from './changed-lines.mjs';
import { assess, parseLcov } from './changed-coverage.mjs';
import { checkWarrants, jobSteps, parseWarrant } from './warrant-check.mjs';
import { changedRustLines, diagnostics, judge } from './clippy-changed.mjs';
import { rustArgs, rustVerdict } from './thin-path.mjs';
import { META, restore, stamp } from './cache-mtimes.mjs';
import { disarmAll, client } from './disarm-armed-prs.mjs';
import { structureAt } from './native-structure.mjs';

let repo;
let baseSha;

before(() => {
  repo = makeBaseRepo();
  baseSha = sh(repo, ['rev-parse', 'HEAD']).trim();
});
after(cleanup);

// A commit on `from` (the base) that changes `files` (path -> text appended, or a function of the old text).
function change(files, from = baseSha) {
  sh(repo, ['checkout', '-q', '--detach', from]);
  for (const [file, edit] of Object.entries(files)) {
    const old = fs.existsSync(path.join(repo, file)) ? read(repo, file) : '';
    write(repo, file, typeof edit === 'function' ? edit(old) : old + edit);
  }
  return commit(repo, `change ${Object.keys(files).join(' ')}`);
}

describe('REQ-002 routes', () => {
  test('doc files', () => {
    for (const f of ['README.md', 'LICENSE', 'docs/embedding.md', 'docs/a/b.md', 'execution/PKG-01/DEL-01-02/ScopeOfWork.md', 'execution/PKG-01/DEL-01-02/deliverable.yaml']) {
      assert.ok(isDocFile(f), f);
    }
    for (const f of ['docs/x.png', 'execution/PRODUCT_STRUCTURE.md', 'execution/notes.md', 'Cargo.toml', 'crates/engine/README.md']) {
      assert.ok(!isDocFile(f), f);
    }
  });

  test('each list of files takes one route', () => {
    const cases = [
      [['README.md', 'docs/harnesses.md'], 'doc'],
      [['execution/PKG-01/DEL-01-03/ScopeOfWork.md'], 'doc'],
      [['execution/PRODUCT_STRUCTURE.md', 'AGENTS.md'], 'structure'],
      [['packages/ui/src/ui/Composer.tsx', 'packages/ui/src/state/reduce.test.ts', 'README.md'], 'interface'],
      [['packages/ui/src/engine/bindings/Event.ts'], 'engine'],
      [['packages/ui/src/engine/types.ts'], 'engine'],
      [['packages/ui/scripts/bindings-index.mjs'], 'engine'],
      [['packages/ui/package.json'], 'engine'],
      [['packages/ui/package-lock.json'], 'engine'],
      [['packages/ui/src/engine/commands.ts'], 'engine'],
      [['packages/ui/src/testing/engine-data/text_turn.json'], 'engine'],
      [['execution/PRODUCT_STRUCTURE.md', 'packages/ui/src/ui/Composer.tsx'], 'engine'],
      [['crates/embedded/src/lib.rs'], 'engine'],
      [['.github/workflows/checks.yml'], 'engine'],
      [['Cargo.lock'], 'engine'],
      [[], 'engine'],
    ];
    for (const [files, route] of cases) assert.equal(routeOf(files).route, route, files.join(', '));
  });

  test('REQ-003 the Rust packages follow the Cargo build graph', () => {
    const ws = workspaceAt(manifestFixture(SYNTHETIC_WORKSPACE));
    assert.deepEqual(ws.map((c) => [c.name, c.deps]), [['core', []], ['adapters', ['core']], ['install', ['adapters']], ['mcp', ['core']], ['app', ['install', 'mcp']]]);
    assert.deepEqual(rustPackagesFor(ws, ['crates/core/src/lib.rs']), ['core', 'adapters', 'install', 'mcp', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/adapters/src/a.rs']), ['adapters', 'install', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/install/src/lib.rs']), ['install', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/mcp/src/lib.rs', 'crates/install/src/lib.rs']), ['install', 'mcp', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/app/src/main.rs']), ['app']);
    for (const f of ['Cargo.toml', 'Cargo.lock', '.github/workflows/checks.yml', 'packages/ui/package.json']) assert.deepEqual(rustPackagesFor(ws, [f]), ws.map((c) => c.name), f);
  });

  test('REQ-003 every live crate reaches itself and every crate that depends on it', () => {
    assert.ok(ALL_CRATES.length > 0 && ALL_CRATES.includes(ENGINE_CRATE), ALL_CRATES.join(', '));
    for (const c of WORKSPACE) {
      assert.ok(!c.deps.includes(c.name), c.name);
      const picked = rustPackagesFor(WORKSPACE, [`${c.dir}/src/lib.rs`]);
      assert.ok(picked.includes(c.name), c.name);
      assert.deepEqual(picked, ALL_CRATES.filter((n) => picked.includes(n)), 'in member order');
      for (const o of WORKSPACE) {
        const uses = o.deps.some((d) => picked.includes(d));
        assert.equal(picked.includes(o.name), o === c || uses, `${c.name} -> ${o.name}`);
      }
    }
    assert.deepEqual(rustPackagesFor(WORKSPACE, ['packages/ui/src/engine/bindings/Event.ts']), dependents(WORKSPACE, [bindingsCrate(WORKSPACE)]));
    assert.deepEqual(rustPackagesFor(WORKSPACE, ['packages/ui/src/engine/commands.ts']), dependents(WORKSPACE, ['chirality-engine-tauri']));
    for (const f of ['Cargo.toml', 'Cargo.lock', '.github/workflows/checks.yml', 'packages/ui/package.json']) assert.deepEqual(rustPackagesFor(WORKSPACE, [f]), ALL_CRATES, f);
  });

  // VER-002: the steps on commits built to touch one kind of file.
  test('VER-002 scratch commits run their route\'s steps and no other', () => {
    const at = (files) => classify({ root: repo, base: baseSha, head: change(files) });
    const patches = 'crates/engine/src/testkit/export/patches.json';
    assert.ok(fs.existsSync(path.join(REPO, patches)));
    const dataOnly = at({ [patches]: '\n' });
    assert.equal(dataOnly.route, 'engine');
    assert.ok(dataOnly.rustPackages.includes(ENGINE_CRATE));
    const doc = at({ 'README.md': '\nmore\n', 'docs/harnesses.md': '\nmore\n' });
    const pkg = at({ 'execution/PKG-01/DEL-01-02/ScopeOfWork.md': '\n' });
    const structure = at({ 'execution/PRODUCT_STRUCTURE.md': '\n' });
    const ui = at({ 'packages/ui/src/ui/theme.ts': '\nexport const thinPathProbe = 1;\n' });
    const index = at({ 'packages/ui/scripts/bindings-index.mjs': '\n' });
    const manifest = at({ 'packages/ui/package.json': (t) => t.replace('"private": true', '"private": true ') });
    const anchor = at({ 'crates/anchor/src/probe.rs': '\n' });
    const engine = at({ 'crates/engine/src/managed.rs': '\n' });
    const tauri = at({ 'crates/tauri/src/lib.rs': '\n' });
    for (const r of [doc, pkg, structure]) {
      assert.deepEqual(stepsOf(r), ['safety scan', 'boundary check', 'router report', 'warrant check'], r.route);
    }
    assert.deepEqual([doc.route, pkg.route, structure.route], ['doc', 'doc', 'structure']);
    assert.equal(ui.route, 'interface');
    const uiSteps = stepsOf(ui).join('; ');
    assert.match(uiSteps, /ui typecheck; ui tests; consumer check/);
    assert.match(uiSteps, /thin path \(mod05\)/);
    assert.doesNotMatch(uiSteps, /clippy|rust|mutation|bindings/);
    for (const r of [index, manifest]) {
      assert.equal(r.route, 'engine');
      assert.equal(r.bindings, true);
    }
    assert.deepEqual([anchor.rustPackages, engine.rustPackages, tauri.rustPackages], ['crates/anchor/src/probe.rs', 'crates/engine/src/managed.rs', 'crates/tauri/src/lib.rs'].map(reach));
    for (const r of [anchor, engine, tauri]) assert.equal(r.bindings, r.rustPackages.includes(bindingsCrate(WORKSPACE)));
    for (const r of [anchor, engine, tauri]) {
      assert.equal(r.thinPath, 'all');
      assert.match(stepsOf(r).join('; '), /ui tests; consumer check; clippy; rust tests/);
    }
  });

  test('without a usable pair the route is engine, with every crate', () => {
    for (const pair of [{ base: '', head: 'HEAD' }, { base: 'no-such-rev', head: 'HEAD' }, { base: baseSha, head: baseSha }]) {
      const r = classify({ root: repo, ...pair });
      assert.equal(r.route, 'engine', JSON.stringify(pair));
      assert.deepEqual(r.rustPackages, ALL_CRATES);
      assert.equal(r.bindings, true);
      assert.equal(r.base === null, pair.base !== baseSha, 'only a readable pair is passed on to the steps that diff it');
    }
  });

  test('the CLI writes GitHub step outputs', () => {
    const head = change({ 'packages/ui/src/ui/theme.ts': '\n' });
    const out = path.join(os.tmpdir(), `gate-route-${process.pid}.txt`);
    const r = runScript('gate-route.mjs', ['--base', baseSha, '--head', head, '--root', repo, '--github-output', out]);
    assert.equal(r.status, 0, r.stderr);
    assert.match(fs.readFileSync(out, 'utf8'), /^route=interface\nrust=false\nrust_packages=\nui=true\nbindings=false\nthin_path=mod05\ngate_scripts=false\nbase=[0-9a-f]{40}\nhead=[0-9a-f]{40}\n$/);
    fs.rmSync(out);
  });
});

// Every Deliverable's ScopeOfWork.md, so any warranted step resolves as in the repository.
const scopes = () => fs.readdirSync(path.join(REPO, 'execution'), { withFileTypes: true })
  .filter((p) => p.isDirectory() && /^PKG-\d{2}$/.test(p.name))
  .flatMap((p) => fs.readdirSync(path.join(REPO, 'execution', p.name)).filter((d) => /^DEL-\d{2}-\d{2}$/.test(d)).map((d) => `execution/${p.name}/${d}/ScopeOfWork.md`))
  .filter((f) => fs.existsSync(path.join(REPO, f)));

describe('REQ-001 warrants', () => {
  const copy = (edit, job = 'harness') => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'warrants-'));
    for (const f of ['.github/workflows/checks.yml', 'execution/PRODUCT_STRUCTURE.md', ...scopes()]) write(dir, f, read(REPO, f));
    if (edit) write(dir, '.github/workflows/checks.yml', edit(read(dir, '.github/workflows/checks.yml')));
    const result = checkWarrants({ root: dir, job });
    fs.rmSync(dir, { recursive: true, force: true });
    return result;
  };

  test('every step of harness has a warrant that resolves', () => {
    const result = checkWarrants({ root: REPO });
    assert.deepEqual(result.problems, []);
    assert.ok(result.steps.length >= 15);
  });

  test('review probes stay outside required checks and nightly', () => {
    for (const workflow of ['checks', 'nightly']) {
      const text = read(REPO, `.github/workflows/${workflow}.yml`);
      assert.doesNotMatch(text, /diff-mutants|cargo-mutants|cargo mutants|llvm-cov|--coverage|changed-coverage|local-coverage|gate-attacks.mjs .*--case/);
    }
  });

  test('a step without a warrant, or naming what does not exist, fails', () => {
    const cases = [
      [(t) => t.replace(/\n {6}# Warrant: [^\n]*\n( {6}- name: Boundary check)/, '\n$1'), /"Boundary check": no purpose warrant/],
      [(t) => t.replace('# Warrant: DEL-01-02 AC-001 —', '# Warrant: DEL-01-02 AC-099 —'), /DEL-01-02: AC-099 not in execution\/PKG-01\/DEL-01-02\/ScopeOfWork\.md/],
      [(t) => t.replace('# Warrant: DEL-01-02 AC-008; IF-03 —', '# Warrant: DEL-01-02 AC-008; IF-42 —'), /IF-42: not in the Interface Register/],
      [(t) => t.replace('structure: One home —', 'structure: Two homes —'), /structure: "Two homes" is not a rule/],
      [(t) => t.replace('# Warrant: DEL-01-02 AC-001 —', '# Warrant: defect: .github/scripts/no-such.test.mjs —'), /defect: \.github\/scripts\/no-such\.test\.mjs does not exist/],
      [(t) => t.replace('# Warrant: DEL-01-02 AC-001 —', '# Warrant: because —'), /"because" is not a reference/],
      [(t) => t.replace('      - name: Warrant check\n', '      # Warrant: DEL-99-01 AC-001 — nothing.\n      - name: Extra\n        run: "true"\n\n      - name: Warrant check\n'), /"Extra": DEL-99-01: execution\/PKG-99\/DEL-99-01\/ScopeOfWork\.md does not exist/],
    ];
    for (const [edit, problem] of cases) {
      const result = copy(edit);
      assert.equal(result.ok, false, String(problem));
      assert.ok(result.problems.some((p) => problem.test(p)), `${problem}\n${result.problems.join('\n')}`);
    }
  });

  test('a step that cannot fail the job needs none', () => {
    const steps = jobSteps('jobs:\n  harness:\n    steps:\n      - name: Soft\n        continue-on-error: true\n        run: "false"\n', 'harness');
    assert.deepEqual(steps.map((s) => [s.name, s.canFail]), [['Soft', false]]);
    assert.deepEqual(parseWarrant('# Warrant: DEL-01-02 AC-004 AC-005; IF-03 — what').refs.map((r) => r.kind), ['criterion', 'interface']);
  });
});

describe('REQ-004 changed product lines and their coverage', () => {
  const structure = structureAt(REPO, 'HEAD');

  test('test code and declarations are never product lines', () => {
    const kinds = {
      'crates/engine/src/managed.rs': 'rust',
      'crates/embedded/src/bounds_tests.rs': null,
      'crates/tauri/src/tests.rs': null,
      'crates/engine/src/testkit/stub.rs': null,
      'crates/tauri/tests/headless.rs': null,
      'packages/ui/src/state/reduce.ts': 'ui',
      'packages/ui/src/state/reduce.test.ts': null,
      'packages/ui/src/engine/bindings/Event.ts': null,
      'packages/ui/src/engine/types.ts': null,
      'packages/ui/src/ui/styles/page.css': null,
    };
    for (const [file, kind] of Object.entries(kinds)) assert.equal(productKind(structure, file), kind, file);
    assert.equal(productKind(structure, 'crates/engine/src/a.rs', (f) => f === 'crates/engine/src/a.rs'), null, 'a cfg(test) module file');
  });

  test('#[cfg(test)] inline items are found by their lines', () => {
    const src = 'fn a() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn b() { let s = "}"; }\n}\n#[cfg(test)]\n#[path = "x_tests.rs"]\nmod x;\nfn c() {}\n';
    assert.deepEqual(cfgTestRanges(src), [[2, 6]]);
  });

  test('LCOV is read per repository file, and an unexecuted changed line is named', () => {
    const lcov = `SF:${path.join(REPO, 'crates/engine/src/managed.rs')}\nDA:3,1\nDA:4,0\nend_of_record\nSF:src/state/reduce.ts\nDA:9,0\nend_of_record\n`;
    const rust = parseLcov(lcov, REPO, REPO);
    assert.deepEqual([...rust.get('crates/engine/src/managed.rs')], [[3, 1], [4, 0]]);
    assert.ok(parseLcov(lcov, path.join(REPO, 'packages/ui'), REPO).has('packages/ui/src/state/reduce.ts'));
    const out = assess([{ path: 'crates/engine/src/managed.rs', kind: 'rust', lines: [2, 3, 4] }], rust);
    assert.deepEqual(out[0].uncovered, [4]);
    assert.equal(out[0].executable, 2);
  });

  test('empty, truncated or malformed coverage cannot look like a measured gap', () => {
    for (const report of ['', 'SF:\nend_of_record\n', 'SF:a\nSF:b\nend_of_record\n', 'SF:src/a.ts\nDA:2,1\n', 'SF:src/a.ts\nDA:2,?\nend_of_record\n']) {
      assert.throws(() => parseLcov(report, REPO, REPO), /LCOV/);
    }
  });

  test('local measurement refuses another checkout or dirty tracked inputs', () => {
    const file = 'packages/ui/src/ui/theme.ts';
    const head = change({ [file]: '\nexport const probe = 17;\n' });
    const measure = () => runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, '--scope', 'ui']);
    sh(repo, ['checkout', '-q', '--detach', baseSha]);
    const stale = measure();
    sh(repo, ['checkout', '-q', '--detach', head]);
    write(repo, file, read(repo, file).replace('probe = 17', 'probe = 18'));
    const dirty = measure();
    sh(repo, ['checkout', '-q', '--', file]);
    assert.equal(stale.status, 2);
    assert.match(stale.stderr, /is not the checked-out commit/);
    assert.equal(dirty.status, 2);
    assert.match(dirty.stderr, /tracked files differ from the head/);
  });

  for (const flag of ['assume-unchanged', 'skip-worktree']) {
    test(`local measurement refuses tracked inputs hidden by ${flag}`, () => {
      const file = 'packages/ui/src/ui/theme.ts';
      const head = change({ [file]: '\nexport const probe = 17;\n' });
      sh(repo, ['update-index', `--${flag}`, file]);
      try {
        write(repo, file, read(repo, file).replace('probe = 17', 'probe = 18'));
        assert.equal(sh(repo, ['status', '--porcelain', '--untracked-files=no']), '');
        const r = runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, '--scope', 'ui']);
        assert.equal(r.status, 2);
        assert.match(r.stderr, /cannot verify tracked file: packages\/ui\/src\/ui\/theme.ts/);
      } finally {
        sh(repo, ['update-index', `--no-${flag}`, file]);
        sh(repo, ['checkout', '-q', '--', file]);
      }
    });
  }

  test('local measurement rejects a tracked edit during the test run', () => {
    const file = 'packages/ui/src/ui/theme.ts';
    const head = change({ [file]: '\nexport const probe = 17;\n' });
    const stub = 'packages/ui/node_modules/.bin/vitest';
    write(repo, stub, '#!/bin/sh\necho changed >> src/ui/theme.ts\n');
    fs.chmodSync(path.join(repo, stub), 0o755);
    try {
      const r = runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, '--scope', 'ui']);
      assert.equal(r.status, 2);
      assert.match(r.stderr, /tracked files differ from the head/);
    } finally {
      fs.rmSync(path.join(repo, stub));
      sh(repo, ['checkout', '-q', '--', file]);
    }
  });

  // VER-003 on scratch commits, with coverage as the tools report it.
  test('VER-003 an uncovered line is named without failing; a generated declaration only is not reported', () => {
    const lcovFile = path.join(repo, '..', `cov-${process.pid}.lcov`);
    const run = (head, args) => runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, ...args]);

    const rustHead = change({ 'crates/engine/src/managed.rs': '\npub(crate) fn probe(x: u32) -> u32 {\n    x + 1\n}\n' });
    const added = changedProductLines({ root: repo, base: baseSha, head: rustHead }).files[0];
    const body = added.lines.find((n) => read(repo, 'crates/engine/src/managed.rs').split('\n')[n - 1].trim() === 'x + 1');
    fs.writeFileSync(lcovFile, `SF:${path.join(repo, 'crates/engine/src/managed.rs')}\nDA:${body - 1},0\nDA:${body},0\nend_of_record\n`);
    let r = run(rustHead, ['--scope', 'rust', '--lcov-rust', lcovFile]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.match(r.stdout, new RegExp(`^uncovered: crates/engine/src/managed\\.rs:${body}$`, 'm'));

    const uiHead = change({ 'packages/ui/src/ui/theme.ts': '\nexport function thinProbe(n: number) {\n  return n * 2;\n}\n' });
    const line = read(repo, 'packages/ui/src/ui/theme.ts').split('\n').indexOf('  return n * 2;') + 1;
    fs.writeFileSync(lcovFile, `SF:src/ui/theme.ts\nDA:${line},0\nend_of_record\n`);
    r = run(uiHead, ['--scope', 'ui', '--lcov-ui', lcovFile]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.match(r.stdout, new RegExp(`^uncovered: packages/ui/src/ui/theme\\.ts:${line}$`, 'm'));

    assert.equal(run(uiHead, ['--scope', 'ui', '--lcov-ui', lcovFile + '.missing']).status, 2);
    const typeHead = change({ 'packages/ui/src/engine/bindings/Access.ts': '\nexport type Probe = "probe";\n', 'packages/ui/src/engine/types.ts': '\n' });
    fs.writeFileSync(lcovFile, 'SF:src/engine/bindings/Access.ts\nDA:1,0\nDA:2,0\nDA:3,0\nDA:4,0\nDA:5,0\nend_of_record\n');
    r = run(typeHead, ['--scope', 'all', '--lcov-ui', lcovFile, '--lcov-rust', lcovFile]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.match(r.stdout, /no changed product lines/);
    fs.rmSync(lcovFile);
  });
});

describe('REQ-005 diff-scoped mutation needs a Rust product change', () => {
  test('a change with no Rust product line runs no mutant', () => {
    const head = change({ 'crates/engine/src/marker_tests.rs': '\n', 'docs/embedding.md': '\n' });
    const r = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo]);
    assert.equal(r.status, 0, r.stderr);
    assert.equal(r.stdout, 'diff-mutants: no changed Rust product lines\n');
  });

  test('the head must be the checked-out commit', () => {
    const head = change({ 'crates/engine/src/managed.rs': '\n' });
    sh(repo, ['checkout', '-q', '--detach', baseSha]);
    const r = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo]);
    assert.equal(r.status, 2);
    assert.match(r.stderr, /is not the checked-out commit/);
  });
});

hardeningCases({ repo: () => repo, base: () => baseSha, change });
precutCases({ repo: () => repo, base: () => baseSha, change });
renameCases();

describe('REQ-002 clippy fails only on what the change adds', () => {
  test('a warning on a changed line or any error fails; a standing warning does not', () => {
    const msg = (level, file, line, rendered) => JSON.stringify({ reason: 'compiler-message', message: { level, message: rendered, rendered, code: { code: 'clippy::x' }, spans: [{ file_name: file, line_start: line, line_end: line, is_primary: true }] } });
    const out = [msg('warning', 'crates/a.rs', 3, 'w1'), msg('warning', 'crates/a.rs', 9, 'w2'), msg('warning', 'crates/a.rs', 9, 'w2'), msg('error', 'crates/b.rs', 1, 'e1'), '{"reason":"build-finished"}'].join('\n');
    const found = diagnostics(out);
    assert.equal(found.length, 3);
    const verdict = judge(found, new Map([['crates/a.rs', new Set([9])]]));
    assert.deepEqual(verdict.failing.map((d) => d.message), ['w2', 'e1']);
    assert.deepEqual(verdict.standing.map((d) => d.message), ['w1']);
    assert.equal(judge(found.slice(0, 1), new Map()).ok, true);
  });
});

describe('REQ-006 the thin path names the broken stage', () => {
  test('stages pass in order; the first without its line is the broken one', () => {
    const ok = 'thin-path: mod02-engine ok\nthin-path: mod04-tauri ok\n';
    assert.deepEqual(rustVerdict(ok, true), { stages: { 'mod02-engine': 'pass', 'mod04-tauri': 'pass' }, failed: null, detail: null });
    assert.equal(rustVerdict('error[E0308]: mismatched types', false).failed, 'mod02-engine');
    const r = rustVerdict('thin-path: mod02-engine ok\npanicked: mod04-tauri: every event forwarded', false);
    assert.deepEqual([r.failed, r.stages['mod02-engine']], ['mod04-tauri', 'pass']);
    assert.equal(rustVerdict(ok, false).failed, 'mod04-tauri', 'no data written');
  });

  test('the interface stage alone passes on the committed engine data', { skip: !fs.existsSync(path.join(REPO, 'packages/ui/node_modules/.bin/vitest')) && 'packages/ui is not installed' }, () => {
    const out = path.join(os.tmpdir(), `thin-path-${process.pid}.json`);
    const r = runScript('thin-path.mjs', ['--stage', 'mod05', '--output', out]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    const result = JSON.parse(fs.readFileSync(out, 'utf8'));
    assert.deepEqual(result, { commit: sh(REPO, ['rev-parse', 'HEAD']).trim(), mode: 'mod05', stages: { 'mod05-ui': 'pass' }, failed: null });
    fs.rmSync(out);
  });
});

const compilerMessage = (level, spans, text) => JSON.stringify({ reason: 'compiler-message', message: { level, message: text, rendered: text, code: { code: 'clippy::x' }, spans } });
const span = (file, line, primary, expansion = null) => ({ file_name: file, line_start: line, line_end: line, is_primary: primary, expansion });

describe('Round 1 defects', () => {
  // AC-004 AC-005: a file a production target compiles is product code, whatever test code also includes it.
  const checkedByBoth = (head, file) => {
    const changed = changedProductLines({ root: repo, base: baseSha, head, kinds: ['rust'] }).files.find((f) => f.path === file);
    assert.ok(changed, `${file} has changed product lines`);
    const lcov = path.join(os.tmpdir(), `defect-${process.pid}.lcov`);
    fs.writeFileSync(lcov, `SF:${path.join(repo, file)}\n${changed.lines.map((n) => `DA:${n},0`).join('\n')}\nend_of_record\n`);
    const cov = runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, '--scope', 'rust', '--lcov-rust', lcov]);
    fs.rmSync(lcov);
    assert.equal(cov.status, 0, cov.stdout + cov.stderr);
    assert.match(cov.stdout, new RegExp(`^uncovered: ${file.replace(/[.]/g, '\\.')}:${changed.lines[0]}$`, 'm'));
    const cargo = stubCargo();
    const mut = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo], REPO, cargo.env);
    const calls = cargo.calls();
    cargo.done();
    assert.equal(mut.status, 0, mut.stderr);
    assert.match(mut.stdout, new RegExp(`^diff-mutants: .*${file.replace(/[.]/g, '\\.')} \\(`, 'm'));
    assert.ok(calls.some((c) => c[0] === 'mutants'), JSON.stringify(calls));
  };
  const probe = '\npub(crate) fn defect_probe(x: u32) -> u32 {\n    x + 1\n}\n';

  test('defect: a shipped module also declared #[cfg(test)] #[path] in lib.rs is still checked', () => {
    const head = change({ 'crates/engine/src/lib.rs': (t) => t.replace('mod managed;\n', 'mod managed;\n#[cfg(test)]\n#[path = "managed.rs"]\nmod _hide_managed;\n'), 'crates/engine/src/managed.rs': probe });
    assert.match(read(repo, 'crates/engine/src/lib.rs'), /mod _hide_managed;/);
    checkedByBoth(head, 'crates/engine/src/managed.rs');
  });

  test('defect: a shipped module an integration test includes under #[cfg(test)] #[path] is still checked', () => {
    const head = change({ 'crates/engine/tests/hide.rs': '#[cfg(test)]\n#[path = "../src/managed.rs"]\nmod managed;\n', 'crates/engine/src/managed.rs': probe });
    checkedByBoth(head, 'crates/engine/src/managed.rs');
  });

  test('defect: a ; inside [] does not end a #[cfg(test)] item before its body', () => {
    const src = '#[cfg(test)]\nfn helper(x: [u8; 4]) -> u8 {\n    x[0]\n}\nfn shipped() {}\n';
    assert.deepEqual(cfgTestRanges(src), [[1, 4]]);
  });

  test('defect: a crate named by workspace = true from [workspace.dependencies] reaches its dependents', () => {
    const moved = change({
      'Cargo.toml': (t) => t.replace('[workspace.dependencies]\n', '[workspace.dependencies]\nchirality-engine-install = { path = "crates/install/" }\n'),
      'crates/engine/Cargo.toml': (t) => t.replace('chirality-engine-install = { path = "../install" }', 'chirality-engine-install = { workspace = true }'),
    });
    const r = classify({ root: repo, base: moved, head: change({ 'crates/install/src/folder.rs': '\n' }, moved) });
    assert.deepEqual([r.rustPackages, r.bindings], [reach('crates/install/src/folder.rs'), reach('crates/install/src/folder.rs').includes(bindingsCrate(WORKSPACE))]);
    const tables = { 'Cargo.toml': '[workspace]\nmembers = ["crates/a/", "crates/b"]\n\n[workspace.dependencies.a] # shared\npath = "crates/a/"\n', 'crates/a/Cargo.toml': '[package]\nname = "a"\n', 'crates/b/Cargo.toml': '[package]\nname = "b"\n\n[dependencies]\na.workspace = true\n' };
    assert.deepEqual(workspaceAt(manifestFixture(tables)).map((c) => [c.name, c.deps]), [['a', []], ['b', ['a']]]);
  });

  test('defect: a manifest-only change still runs clippy, and an error fails', () => {
    const head = change({ 'crates/engine/Cargo.toml': '\n[lints.clippy]\nlarge_enum_variant = "deny"\n' });
    const run = (out, status) => {
      const cargo = stubCargo({ out, status });
      const r = runScript('clippy-changed.mjs', ['--base', baseSha, '--head', head, '--root', repo], REPO, cargo.env);
      const calls = cargo.calls();
      cargo.done();
      return { ...r, calls };
    };
    let r = run(`${compilerMessage('error', [span('crates/engine/src/events.rs', 10, true)], 'large size difference between variants')}\n`, 101);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.deepEqual(r.calls, [['clippy', '--workspace', '--all-targets', '--locked', '--message-format=json']]);
    assert.match(r.stdout, /^error: crates\/engine\/src\/events\.rs:10: clippy::x large size difference between variants$/m);
    r = run('', 101);
    assert.equal(r.status, 1);
    assert.match(r.stdout, /cargo clippy exited 101/);
    assert.equal(run('', 0).status, 0);
  });

  test('defect: a warning any of whose spans lies on a changed line fails', () => {
    const lines = new Map([['crates/a.rs', new Set([9])]]);
    const expanded = diagnostics(compilerMessage('warning', [span('crates/a.rs', 3, true, { span: span('crates/a.rs', 9, false) })], 'in a macro'));
    const secondary = diagnostics(compilerMessage('warning', [span('crates/a.rs', 3, true), span('crates/a.rs', 9, false)], 'two spans'));
    const elsewhere = diagnostics(compilerMessage('warning', [span('crates/a.rs', 3, true), span('crates/b.rs', 9, false)], 'not here'));
    assert.deepEqual(judge([...expanded, ...secondary, ...elsewhere], lines).failing.map((d) => d.message), ['in a macro', 'two spans']);
  });

  test('defect: a warning whose changed line is only in a child diagnostic fails', () => {
    // clippy::field_reassign_with_default: the primary span is the unchanged
    // reassignment; the changed `Default::default()` line is in a child note.
    const file = 'crates/engine/src/lib.rs';
    const head = change({ [file]: '\npub(crate) fn defect_child() -> u32 {\n    let mut c = Choice::default();\n    c.n = 1;\n    c.n\n}\n' });
    const changed = [...changedRustLines(repo, baseSha, head).lines.get(file)];
    const init = changed.find((n) => read(repo, file).split('\n')[n - 1].includes('Choice::default()'));
    const unchanged = 1;
    assert.ok(!changed.includes(unchanged));
    const text = JSON.stringify({ reason: 'compiler-message', message: { level: 'warning', message: 'field assignment outside of initializer', rendered: 'field_reassign_with_default', code: { code: 'clippy::field_reassign_with_default' }, spans: [span(file, unchanged, true)], children: [{ level: 'note', message: 'consider initializing the variable', spans: [span(file, init, true)], children: [] }] } });
    const cargo = stubCargo({ out: `${text}\n` });
    const r = runScript('clippy-changed.mjs', ['--base', baseSha, '--head', head, '--root', repo], REPO, cargo.env);
    cargo.done();
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stdout, /^warning: crates\/engine\/src\/lib\.rs:1: clippy::field_reassign_with_default field assignment outside of initializer$/m);
    const deep = { level: 'warning', message: 'nested', spans: [span('crates/a.rs', 3, true)], children: [{ spans: [], children: [{ spans: [span('crates/a.rs', 9, false)] }] }] };
    assert.equal(judge(diagnostics(JSON.stringify({ reason: 'compiler-message', message: deep })), new Map([['crates/a.rs', new Set([9])]])).ok, false);
  });

  // AC-001: every step the job runs is found, however YAML writes it.
  const warrants = (edit, outside, setup) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'warrants-'));
    for (const f of ['.github/workflows/checks.yml', 'execution/PRODUCT_STRUCTURE.md', ...scopes()]) write(dir, f, read(REPO, f));
    write(dir, '.github/workflows/checks.yml', edit(read(dir, '.github/workflows/checks.yml')));
    if (outside) write(path.dirname(dir), outside, 'outside\n');
    if (setup) setup(dir);
    try {
      return checkWarrants({ root: dir });
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
      if (outside) fs.rmSync(path.join(path.dirname(dir), outside), { force: true });
    }
  };
  const before = '      # Warrant: DEL-01-02 AC-001 — every step';

  test('defect: a step written as a lone - needs a warrant', () => {
    const r = warrants((t) => t.replace(before, `      -\n        name: Sneaky\n        run: "false"\n\n${before}`));
    assert.equal(r.ok, false);
    assert.ok(r.problems.some((p) => /"Sneaky": no purpose warrant/.test(p)), r.problems.join('\n'));
  });

  test('defect: a comment after steps: is still the job\'s steps', () => {
    const r = warrants((t) => t.replace('    steps:\n', '    steps: # every gate step\n'));
    assert.deepEqual(r.problems, []);
    assert.ok(r.steps.length >= 20);
  });

  test('defect: a - line inside a run: | block is not a step', () => {
    const yaml = 'jobs:\n  harness:\n    steps:\n      # Warrant: DEL-01-02 AC-001 — a.\n      -\n        name: A\n        run: |\n          - name: Phantom\n      # Warrant: DEL-01-02 AC-001 — b.\n      - name: B\n        run: >-\n          - name: Phantom too\n';
    assert.deepEqual(jobSteps(yaml, 'harness').map((s) => [s.name, Boolean(s.warrant)]), [['A', true], ['B', true]]);
  });

  test('defect: a defect: warrant cannot name a file outside the repository', () => {
    const outside = `warrant-outside-${process.pid}.txt`;
    const r = warrants((t) => t.replace('# Warrant: DEL-01-02 AC-001 —', `# Warrant: defect: ../${outside} —`), outside);
    assert.equal(r.ok, false);
    assert.ok(r.problems.some((p) => p.includes(`defect: ../${outside} is not a file of the repository`)), r.problems.join('\n'));
  });

  test('defect: a defect: warrant cannot name a symlink leading outside the repository', () => {
    const outside = `warrant-outside-${process.pid}.txt`;
    const links = (dir) => {
      fs.symlinkSync(path.join(path.dirname(dir), outside), path.join(dir, 'escape.txt'));
      fs.symlinkSync(path.join(dir, 'execution/PRODUCT_STRUCTURE.md'), path.join(dir, 'inside.md'));
    };
    const r = warrants((t) => t.replace('# Warrant: DEL-01-02 AC-001 —', '# Warrant: defect: escape.txt; defect: inside.md —'), outside, links);
    assert.deepEqual(r.problems.filter((p) => p.includes('defect:')).map((p) => p.replace(/^.*: defect:/, 'defect:')), ['defect: escape.txt is not a file of the repository']);
  });

  test('a step warranted by DEL-01-03 resolves', () => {
    const r = warrants((t) => t.replace('# Warrant: DEL-01-02 AC-001 —', '# Warrant: DEL-01-03 AC-001 AC-002 AC-003 AC-004 —'));
    assert.deepEqual(r.problems, []);
  });
});

describe('REQ-008 the cached Rust build is reused', () => {
  test('files unchanged since the stamped commit take its build start; changed ones keep theirs', () => {
    const target = fs.mkdtempSync(path.join(os.tmpdir(), 'cache-target-'));
    const stamped = change({ 'crates/engine/src/managed.rs': '\n' });
    const mtime = (f) => Math.floor(fs.statSync(path.join(repo, f)).mtimeMs / 1000);
    const built = Date.now() - 3_600_000;
    assert.equal(restore({ root: repo, target, now: built }).reason, 'no stamp in the cache');
    assert.equal(stamp({ root: repo, target }).sha, stamped);
    const meta = JSON.parse(read(target, META));
    assert.deepEqual(meta, { sha: stamped, started: Math.floor(built / 1000) - 1, dirty: [] });
    change({ 'crates/embedded/src/budget.rs': '\n' }, stamped);
    write(repo, 'crates/tauri/src/lib.rs', `${read(repo, 'crates/tauri/src/lib.rs')}\n`);
    const now = Date.now();
    const r = restore({ root: repo, target, now });
    assert.deepEqual([r.sha, r.changed], [stamped, 2]);
    assert.equal(mtime('crates/engine/src/managed.rs'), meta.started);
    for (const f of ['crates/embedded/src/budget.rs', 'crates/tauri/src/lib.rs']) assert.ok(mtime(f) > meta.started, f);
    sh(repo, ['checkout', '-q', '--', 'crates/tauri/src/lib.rs']);
    write(target, META, JSON.stringify({ ...meta, sha: 'f'.repeat(40) }));
    assert.match(restore({ root: repo, target, now }).reason, /is not a commit here/);
    fs.rmSync(target, { recursive: true, force: true });
  });

  test('the thin path builds with the packages the tests built', () => {
    assert.deepEqual(rustArgs([]), ['test', '--locked', '-p', 'chirality-engine-tauri', '--test', 'thin_path']);
    assert.deepEqual(rustArgs(ALL_CRATES).filter((a) => a !== '-p').slice(2, 2 + ALL_CRATES.length), ALL_CRATES);
  });
});

// A stand-in for GitHub's GraphQL API: `count` open pull requests, those in
// `armedAt` armed; `refuse` names pull requests whose disarm is refused.
function fakeGitHub({ count, armedAt, refuse = [] }) {
  const prs = Array.from({ length: count }, (_, i) => ({ id: `PR_${i + 1}`, number: i + 1, autoMergeRequest: armedAt.includes(i + 1) ? { enabledAt: '2026-01-01T00:00:00Z' } : null }));
  const seen = { pages: 0, disarms: [], auth: new Set() };
  const server = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      seen.auth.add(req.headers.authorization);
      const { query, variables } = JSON.parse(body);
      let reply;
      if (query.includes('disablePullRequestAutoMerge')) {
        const pr = prs.find((p) => p.id === variables.id);
        seen.disarms.push(pr.number);
        if (refuse.includes(pr.number)) reply = { errors: [{ message: `cannot disable #${pr.number}` }] };
        else {
          pr.autoMergeRequest = null;
          reply = { data: { disablePullRequestAutoMerge: { pullRequest: { number: pr.number, autoMergeRequest: null } } } };
        }
      } else {
        seen.pages += 1;
        const from = variables.cursor ? Number(variables.cursor) : 0;
        const nodes = prs.slice(from, from + 100);
        const next = from + 100 < prs.length;
        reply = { data: { repository: { pullRequests: { nodes, pageInfo: { hasNextPage: next, endCursor: next ? String(from + 100) : null } } } } };
      }
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify(reply));
    });
  });
  return new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve({ server, prs, seen, url: `http://127.0.0.1:${server.address().port}/graphql` })));
}

function runDisarm(url) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [path.join(SCRIPTS, 'disarm-armed-prs.mjs')], { env: { ...process.env, GITHUB_TOKEN: 'test-token', GITHUB_REPOSITORY: 'owner/repo', GITHUB_GRAPHQL_URL: url } });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (d) => (stdout += d));
    child.stderr.on('data', (d) => (stderr += d));
    child.on('close', (status) => resolve({ status, stdout, stderr }));
  });
}

describe('REQ-007 every armed pull request is disarmed', () => {
  test('across pages, leaving unarmed ones alone, and verified after', async () => {
    const gh = await fakeGitHub({ count: 230, armedAt: [3, 101, 150, 229] });
    const r = await runDisarm(gh.url);
    gh.server.close();
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(gh.seen.disarms, [3, 101, 150, 229]);
    assert.equal(gh.seen.pages, 6, 'three pages before and three after');
    assert.deepEqual([...gh.seen.auth], ['bearer test-token']);
    assert.equal(gh.prs.filter((p) => p.autoMergeRequest).length, 0);
    assert.match(r.stdout, /4 disarmed; no open pull request is armed/);
  });

  test('a pull request left armed fails, named', async () => {
    const gh = await fakeGitHub({ count: 5, armedAt: [2, 4], refuse: [4] });
    const r = await runDisarm(gh.url);
    gh.server.close();
    assert.equal(r.status, 1);
    assert.match(r.stderr, /could not disarm #4: cannot disable #4/);
    assert.match(r.stderr, /still armed: #4/);
    assert.equal(gh.prs[1].autoMergeRequest, null);
  });

  test('an API failure fails', async () => {
    const graphql = client({ url: 'http://127.0.0.1:9/graphql', token: 't', fetchImpl: async () => ({ ok: false, status: 502, json: async () => null }) });
    await assert.rejects(disarmAll({ graphql, repository: 'owner/repo', log: () => {} }), /HTTP 502/);
  });
});
