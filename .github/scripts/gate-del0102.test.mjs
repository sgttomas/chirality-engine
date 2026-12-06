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
import { spawn, spawnSync } from 'node:child_process';
import { after, before, describe, test } from 'node:test';
import { REPO, SCRIPTS, cleanup, commit, makeBaseRepo, read, runScript, sh, write } from './gate-test-repo.mjs';
import { ENGINE_CRATE, classify, dependents, isDocFile, routeOf, rustPackagesFor, stepsOf, workspaceAt } from './gate-route.mjs';
import { exactName, mutationPlan } from './diff-mutants.mjs';
import { cfgTestItems, changedProductLines, productKind } from './changed-lines.mjs';
import { assess, parseLcov } from './changed-coverage.mjs';
import { checkWarrants, jobSteps, parseWarrant } from './warrant-check.mjs';
import { changedRustLines, diagnostics, judge } from './clippy-changed.mjs';
import { rustArgs, rustVerdict } from './thin-path.mjs';
import { META, restore, stamp } from './cache-mtimes.mjs';
import { disarmAll, client } from './disarm-armed-prs.mjs';
import { parseStructure } from './product-structure.mjs';
import { activeLines, jobFields, stepFields } from './gate-attack-wiring.mjs';

// The live workspace, read as the gate reads it: every crate, in member order,
// and the crates a file's change reaches.
const WORKSPACE = workspaceAt((f) => (fs.existsSync(path.join(REPO, f)) ? read(REPO, f) : null));
const ALL = WORKSPACE.map((c) => c.name);
const ownerOf = (file) => WORKSPACE.find((c) => file.startsWith(`${c.dir}/`)).name;
const reach = (file) => dependents(WORKSPACE, [ownerOf(file)]);

// A workspace of five crates, each kind of edge among them: a path dependency,
// a development dependency, and one inherited from [workspace.dependencies].
const SYNTHETIC = {
  'Cargo.toml': '[workspace]\nmembers = ["crates/core", "crates/adapters", "crates/install", "crates/mcp", "crates/app/"]\n\n[workspace.dependencies]\ncore = { path = "crates/core" }\n',
  'crates/core/Cargo.toml': '[package]\nname = "core"\n',
  'crates/adapters/Cargo.toml': '[package]\nname = "adapters"\n\n[dependencies]\ncore = { path = "../core" }\n',
  'crates/install/Cargo.toml': '[package]\nname = "install"\n\n[dev-dependencies]\nadapters = { path = "../adapters" }\n',
  'crates/mcp/Cargo.toml': '[package]\nname = "mcp"\n\n[dependencies]\ncore.workspace = true\n',
  'crates/app/Cargo.toml': '[package]\nname = "app"\n\n[dependencies]\ninstall = { path = "../install" }\nmcp = { path = "../mcp" }\n',
};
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
    const ws = workspaceAt((f) => SYNTHETIC[f] ?? null);
    assert.deepEqual(ws.map((c) => [c.name, c.deps]), [['core', []], ['adapters', ['core']], ['install', ['adapters']], ['mcp', ['core']], ['app', ['install', 'mcp']]]);
    assert.deepEqual(rustPackagesFor(ws, ['crates/core/src/lib.rs']), ['core', 'adapters', 'install', 'mcp', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/adapters/src/a.rs']), ['adapters', 'install', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/install/src/lib.rs']), ['install', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/mcp/src/lib.rs', 'crates/install/src/lib.rs']), ['install', 'mcp', 'app']);
    assert.deepEqual(rustPackagesFor(ws, ['crates/app/src/main.rs']), ['app']);
    for (const f of ['Cargo.toml', 'Cargo.lock', '.github/workflows/checks.yml', 'packages/ui/package.json']) assert.deepEqual(rustPackagesFor(ws, [f]), ws.map((c) => c.name), f);
  });

  test('REQ-003 every live crate reaches itself and every crate that depends on it', () => {
    assert.ok(ALL.length > 0 && ALL.includes(ENGINE_CRATE), ALL.join(', '));
    for (const c of WORKSPACE) {
      const picked = rustPackagesFor(WORKSPACE, [`${c.dir}/src/lib.rs`]);
      assert.equal(picked[0], c.name);
      for (const o of WORKSPACE) {
        const uses = o.deps.some((d) => picked.includes(d));
        assert.equal(picked.includes(o.name), o === c || uses, `${c.name} -> ${o.name}`);
      }
    }
    assert.deepEqual(rustPackagesFor(WORKSPACE, ['packages/ui/src/engine/bindings/Event.ts']), dependents(WORKSPACE, [ENGINE_CRATE]));
    assert.deepEqual(rustPackagesFor(WORKSPACE, ['packages/ui/src/engine/commands.ts']), dependents(WORKSPACE, ['chirality-engine-tauri']));
    for (const f of ['Cargo.toml', 'Cargo.lock', '.github/workflows/checks.yml', 'packages/ui/package.json']) assert.deepEqual(rustPackagesFor(WORKSPACE, [f]), ALL, f);
  });

  // VER-002: the steps on commits built to touch one kind of file.
  test('VER-002 scratch commits run their route\'s steps and no other', () => {
    const at = (files) => classify({ root: repo, base: baseSha, head: change(files) });
    const doc = at({ 'README.md': '\nmore\n', 'docs/harnesses.md': '\nmore\n' });
    const pkg = at({ 'execution/PKG-01/DEL-01-02/ScopeOfWork.md': '\n' });
    const structure = at({ 'execution/PRODUCT_STRUCTURE.md': '\n' });
    const ui = at({ 'packages/ui/src/ui/theme.ts': '\nexport const thinPathProbe = 1;\n' });
    const index = at({ 'packages/ui/scripts/bindings-index.mjs': '\n' });
    const manifest = at({ 'packages/ui/package.json': (t) => t.replace('"private": true', '"private": true ') });
    const embedded = at({ 'crates/embedded/src/budget.rs': '\n' });
    const engine = at({ 'crates/engine/src/marker.rs': '\n' });
    const tauri = at({ 'crates/tauri/src/lib.rs': '\n' });
    for (const r of [doc, pkg, structure]) {
      assert.deepEqual(stepsOf(r), ['safety scan', 'boundary check', 'router report', 'warrant check'], r.route);
    }
    assert.deepEqual([doc.route, pkg.route, structure.route], ['doc', 'doc', 'structure']);
    assert.equal(ui.route, 'interface');
    const uiSteps = stepsOf(ui).join('; ');
    assert.match(uiSteps, /ui typecheck; ui tests with changed-line coverage; consumer check/);
    assert.match(uiSteps, /thin path \(mod05\)/);
    assert.doesNotMatch(uiSteps, /clippy|rust|mutation|bindings/);
    for (const r of [index, manifest]) {
      assert.equal(r.route, 'engine');
      assert.equal(r.bindings, true);
    }
    assert.deepEqual([embedded.rustPackages, engine.rustPackages, tauri.rustPackages], ['crates/embedded/src/budget.rs', 'crates/engine/src/marker.rs', 'crates/tauri/src/lib.rs'].map(reach));
    for (const r of [embedded, engine, tauri]) assert.equal(r.bindings, r.rustPackages.includes(ENGINE_CRATE));
    for (const r of [embedded, engine, tauri]) {
      assert.equal(r.thinPath, 'all');
      assert.match(stepsOf(r).join('; '), /ui tests with changed-line coverage; consumer check; clippy; rust tests/);
    }
  });

  test('without a usable pair the route is engine, with every crate', () => {
    for (const pair of [{ base: '', head: 'HEAD' }, { base: 'no-such-rev', head: 'HEAD' }, { base: baseSha, head: baseSha }]) {
      const r = classify({ root: repo, ...pair });
      assert.equal(r.route, 'engine', JSON.stringify(pair));
      assert.deepEqual(r.rustPackages, ALL);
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

  test('every step of mutation, which fails main, has a warrant that resolves', () => {
    const result = checkWarrants({ root: REPO, job: 'mutation' });
    assert.deepEqual(result.problems, []);
    assert.deepEqual(result.steps.map((s) => s.name), ['actions/checkout@v4', 'Setup Node', 'Restore Cargo cache', 'Install cargo-mutants', 'Diff-scoped mutation']);
    const bare = copy((t) => t.replace(/\n {6}# Warrant: [^\n]*\n( {6}- name: Diff-scoped mutation)/, '\n$1'), 'mutation');
    assert.equal(bare.problems.length, 1, bare.problems.join('\n'));
    assert.match(bare.problems[0], /"Diff-scoped mutation": no purpose warrant/);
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
  const { structure } = parseStructure(read(REPO, 'execution/PRODUCT_STRUCTURE.md'));

  test('test code and declarations are never product lines', () => {
    const kinds = {
      'crates/engine/src/marker.rs': 'rust',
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

  test('#[cfg(test)] items are found by their lines and module files', () => {
    const src = 'fn a() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn b() { let s = "}"; }\n}\n#[cfg(test)]\n#[path = "x_tests.rs"]\nmod x;\nfn c() {}\n';
    assert.deepEqual(cfgTestItems(src), { ranges: [[2, 6]], modules: [{ name: 'x', path: 'x_tests.rs' }] });
  });

  test('LCOV is read per repository file, and an unexecuted changed line is named', () => {
    const lcov = `SF:${path.join(REPO, 'crates/engine/src/marker.rs')}\nDA:3,1\nDA:4,0\nend_of_record\nSF:src/state/reduce.ts\nDA:9,0\nend_of_record\n`;
    const rust = parseLcov(lcov, REPO, REPO);
    assert.deepEqual([...rust.get('crates/engine/src/marker.rs')], [[3, 1], [4, 0]]);
    assert.ok(parseLcov(lcov, path.join(REPO, 'packages/ui'), REPO).has('packages/ui/src/state/reduce.ts'));
    const out = assess([{ path: 'crates/engine/src/marker.rs', kind: 'rust', lines: [2, 3, 4] }], rust);
    assert.deepEqual(out[0].uncovered, [4]);
    assert.equal(out[0].executable, 2);
  });

  // VER-003 on scratch commits, with coverage as the tools report it.
  test('VER-003 an uncovered line fails naming it; a generated declaration only is not reported', () => {
    const lcovFile = path.join(repo, '..', `cov-${process.pid}.lcov`);
    const run = (head, args) => runScript('changed-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, ...args]);

    const rustHead = change({ 'crates/engine/src/marker.rs': '\npub(crate) fn probe(x: u32) -> u32 {\n    x + 1\n}\n' });
    const added = changedProductLines({ root: repo, base: baseSha, head: rustHead }).files[0];
    const body = added.lines.find((n) => read(repo, 'crates/engine/src/marker.rs').split('\n')[n - 1].trim() === 'x + 1');
    fs.writeFileSync(lcovFile, `SF:${path.join(repo, 'crates/engine/src/marker.rs')}\nDA:${body - 1},0\nDA:${body},0\nend_of_record\n`);
    let r = run(rustHead, ['--scope', 'rust', '--lcov-rust', lcovFile]);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stdout, new RegExp(`^uncovered: crates/engine/src/marker\\.rs:${body}$`, 'm'));

    const uiHead = change({ 'packages/ui/src/ui/theme.ts': '\nexport function thinProbe(n: number) {\n  return n * 2;\n}\n' });
    const line = read(repo, 'packages/ui/src/ui/theme.ts').split('\n').indexOf('  return n * 2;') + 1;
    fs.writeFileSync(lcovFile, `SF:src/ui/theme.ts\nDA:${line},0\nend_of_record\n`);
    r = run(uiHead, ['--scope', 'ui', '--lcov-ui', lcovFile]);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stdout, new RegExp(`^uncovered: packages/ui/src/ui/theme\\.ts:${line}$`, 'm'));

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
    const head = change({ 'crates/engine/src/marker.rs': '\n' });
    sh(repo, ['checkout', '-q', '--detach', baseSha]);
    const r = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo]);
    assert.equal(r.status, 2);
    assert.match(r.stderr, /is not the checked-out commit/);
  });
});

// A stand-in `cargo mutants`: each run reports the outcomes `plan` gives its
// test packages (joined by spaces), narrowed to the names its `--re` match.
function stubMutants(plan) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stub-mutants-'));
  write(dir, 'plan.json', JSON.stringify(plan));
  const script = `#!/usr/bin/env node
const fs = require('fs');
const path = require('path');
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(path.join(dir, 'log.txt'))}, JSON.stringify(args) + '\\n');
const values = (flag) => args.flatMap((a, i) => (a === flag ? [args[i + 1]] : []));
const res = values('--re').map((r) => new RegExp(r));
const got = JSON.parse(fs.readFileSync(${JSON.stringify(path.join(dir, 'plan.json'))}, 'utf8'))[values('--test-package').join(' ')] ?? {};
const out = path.join(values('--output')[0], 'mutants.out');
fs.mkdirSync(out, { recursive: true });
let missed = 0;
for (const o of ['caught', 'missed', 'timeout', 'unviable']) {
  const names = (got[o] ?? []).filter((n) => res.length === 0 || res.some((r) => r.test(n)));
  if (o === 'missed') missed = names.length;
  fs.writeFileSync(path.join(out, o + '.txt'), names.map((n) => n + '\\n').join(''));
}
process.exit(missed > 0 ? 2 : 0);
`;
  write(dir, 'cargo', script);
  fs.chmodSync(path.join(dir, 'cargo'), 0o755);
  const calls = () => (fs.existsSync(path.join(dir, 'log.txt')) ? read(dir, 'log.txt').trim().split('\n').map((l) => JSON.parse(l)) : []);
  return { env: { PATH: `${dir}${path.delimiter}${process.env.PATH}` }, calls, done: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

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
  const run = (plan, extra = []) => {
    const head = change({ [ANCHOR]: probe, [TAURI]: probe });
    const cargo = stubMutants(plan);
    const r = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo, ...extra], REPO, cargo.env);
    const calls = cargo.calls();
    cargo.done();
    return { ...r, calls };
  };

  test('the plan: one run per crate, its dependents for the survivors; explicit packages make one run', () => {
    const ws = workspaceAt((f) => SYNTHETIC[f] ?? null);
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
    const r = run({
      [own]: { caught: [A1], missed: [A2, A3, A4], timeout: [A5] },
      [below.join(' ')]: { caught: [A1, A2], missed: [A3], unviable: [A4] },
      [ownerOf(TAURI)]: { caught: [T1] },
    });
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stdout, /^diff-mutants: 3 caught, 1 missed, 1 timed out, 1 unviable in /m);
    assert.deepEqual(r.stdout.split('\n').filter((l) => l.startsWith('missed: ')), [`missed: ${A3}`]);
    assert.match(r.stdout, new RegExp(`^  ${own}: 3 survived its own tests; 2 of them killed by the tests of ${below.join(', ')}$`, 'm'));
    assert.deepEqual(r.calls.map((c) => [flag(c, '--test-package'), flag(c, '--re')]), [
      [[own], []],
      [below, [A2, A3, A4].map(exactName)],
      [[ownerOf(TAURI)], []],
    ]);
    assert.ok(r.calls.every((c) => c[0] === 'mutants' && flag(c, '--in-diff').length === 1));
  });

  test('a mutant a dependent crate catches passes; nothing its own crate catches runs again', () => {
    const r = run({ [own]: { caught: [A1], missed: [A2] }, [below.join(' ')]: { caught: [A2] } });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.match(r.stdout, /^diff-mutants: 2 caught, 0 missed, /m);
    const all = run({ [own]: { caught: [A1, A2] } });
    assert.equal(all.status, 0, all.stdout + all.stderr);
    assert.deepEqual(all.calls.map((c) => flag(c, '--test-package')), [[own], [ownerOf(TAURI)]]);
  });

  test('a survivor the dependents\' run does not examine fails the run', () => {
    const r = run({ [own]: { missed: [A2, A3] }, [below.join(' ')]: { caught: [A2] } });
    assert.equal(r.status, 2, r.stdout + r.stderr);
    assert.match(r.stderr, new RegExp(`did not examine: ${exactName(A3).slice(1, -1)}`));
  });

  test('explicit --rust-packages run every mutant once against them', () => {
    const r = run({ [`${own} ${ownerOf(TAURI)}`]: { caught: [A1, T1], missed: [A2] } }, ['--rust-packages', `${own} ${ownerOf(TAURI)}`]);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.deepEqual(r.calls.map((c) => [flag(c, '--test-package'), flag(c, '--re')]), [[[own, ownerOf(TAURI)], []]]);
    assert.match(r.stdout, new RegExp(`^missed: ${exactName(A2).slice(1, -1)}$`, 'm'));
  });
});

// A GitHub expression of `needs.*.result`, `github.*`, `always()`, `==`,
// `&&`, `||` and parentheses, evaluated.
function evaluate(expression, ctx) {
  const js = expression
    .replace(/always\(\)/g, 'true')
    .replace(/needs\.(\w+)\.result/g, (_, job) => JSON.stringify(ctx[job]))
    .replace(/github\.event_name/g, JSON.stringify(ctx.event))
    .replace(/github\.ref/g, JSON.stringify(ctx.ref))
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

// A stand-in `cargo` on PATH: logs its arguments, prints `out`, exits `status`.
function stubCargo({ out = '', status = 0 } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stub-cargo-'));
  write(dir, 'out.txt', out);
  write(dir, 'cargo', `#!/usr/bin/env node\nconst fs = require('fs');\nfs.appendFileSync(${JSON.stringify(path.join(dir, 'log.txt'))}, JSON.stringify(process.argv.slice(2)) + '\\n');\nprocess.stdout.write(fs.readFileSync(${JSON.stringify(path.join(dir, 'out.txt'))}, 'utf8'));\nprocess.exit(${status});\n`);
  fs.chmodSync(path.join(dir, 'cargo'), 0o755);
  const calls = () => (fs.existsSync(path.join(dir, 'log.txt')) ? read(dir, 'log.txt').trim().split('\n').map((l) => JSON.parse(l)) : []);
  return { env: { PATH: `${dir}${path.delimiter}${process.env.PATH}` }, calls, done: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

describe('REQ-004 local coverage runs in the order harness runs it', () => {
  const run = (head, extra = []) => {
    const cargo = stubCargo();
    const r = runScript('local-coverage.mjs', ['--base', baseSha, '--head', head, '--root', repo, ...extra], REPO, cargo.env);
    const calls = cargo.calls();
    cargo.done();
    return { ...r, calls };
  };

  test('a change with no Rust route measures nothing', () => {
    const r = run(change({ 'docs/embedding.md': '\n' }));
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout, /^local-coverage: route doc runs no Rust coverage$/m);
    assert.deepEqual(r.calls, []);
  });

  test('instrumented from a clean workspace: tests, bindings, then the thin path with the same packages', () => {
    const file = 'crates/engine/src/marker.rs';
    const r = run(change({ [file]: '\n' }));
    const p = reach(file).flatMap((n) => ['-p', n]);
    assert.deepEqual(r.calls, [
      ['llvm-cov', 'show-env', '--sh'],
      ['llvm-cov', 'clean', '--workspace'],
      ['test', '--locked', '--tests', ...p],
      ['test', '--locked', '--tests', ...p, 'export_bindings'],
      rustArgs(reach(file)),
    ]);
    assert.equal(r.status, 2, 'a stand-in cargo writes no thin-path data');
    assert.match(r.stderr, /^local-coverage: thin path exited 1$/m);
  });

  test('the head must be the checked-out commit, with no tracked file changed', () => {
    const head = change({ 'crates/engine/src/marker.rs': '\n' });
    write(repo, 'crates/engine/src/marker.rs', `${read(repo, 'crates/engine/src/marker.rs')}\n`);
    let r = run(head);
    sh(repo, ['checkout', '-q', '--', 'crates/engine/src/marker.rs']);
    assert.equal(r.status, 2);
    assert.match(r.stderr, /tracked files differ from the head/);
    sh(repo, ['checkout', '-q', '--detach', baseSha]);
    r = run(head);
    assert.equal(r.status, 2);
    assert.match(r.stderr, /is not the checked-out commit/);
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
    assert.equal(cov.status, 1, cov.stdout + cov.stderr);
    assert.match(cov.stdout, new RegExp(`^uncovered: ${file.replace(/[.]/g, '\\.')}:${changed.lines[0]}$`, 'm'));
    const cargo = stubCargo();
    const mut = runScript('diff-mutants.mjs', ['--base', baseSha, '--head', head, '--root', repo], REPO, cargo.env);
    const calls = cargo.calls();
    cargo.done();
    assert.equal(mut.status, 0, mut.stderr);
    assert.match(mut.stdout, new RegExp(`^diff-mutants: .*${file.replace(/[.]/g, '\\.')} \\(`, 'm'));
    assert.equal(calls[0]?.[0], 'mutants');
  };
  const probe = '\npub(crate) fn defect_probe(x: u32) -> u32 {\n    x + 1\n}\n';

  test('defect: a shipped module also declared #[cfg(test)] #[path] in lib.rs is still checked', () => {
    const head = change({ 'crates/engine/src/lib.rs': (t) => t.replace('mod marker;\n', 'mod marker;\n#[cfg(test)]\n#[path = "marker.rs"]\nmod _hide_marker;\n'), 'crates/engine/src/marker.rs': probe });
    checkedByBoth(head, 'crates/engine/src/marker.rs');
  });

  test('defect: a shipped module an integration test includes under #[cfg(test)] #[path] is still checked', () => {
    const head = change({ 'crates/engine/tests/hide.rs': '#[cfg(test)]\n#[path = "../src/marker.rs"]\nmod marker;\n', 'crates/engine/src/marker.rs': probe });
    checkedByBoth(head, 'crates/engine/src/marker.rs');
  });

  test('defect: a ; inside [] does not end a #[cfg(test)] item before its body', () => {
    const src = '#[cfg(test)]\nfn helper(x: [u8; 4]) -> u8 {\n    x[0]\n}\nfn shipped() {}\n';
    assert.deepEqual(cfgTestItems(src), { ranges: [[1, 4]], modules: [] });
  });

  test('defect: a crate named by workspace = true from [workspace.dependencies] reaches its dependents', () => {
    const moved = change({
      'Cargo.toml': (t) => t.replace('[workspace.dependencies]\n', '[workspace.dependencies]\nchirality-engine-embedded = { path = "crates/embedded/" }\n'),
      'crates/engine/Cargo.toml': (t) => t.replace('chirality-engine-embedded = { path = "../embedded" }', 'chirality-engine-embedded = { workspace = true }'),
    });
    const r = classify({ root: repo, base: moved, head: change({ 'crates/embedded/src/budget.rs': '\n' }, moved) });
    assert.deepEqual([r.rustPackages, r.bindings], [reach('crates/embedded/src/budget.rs'), true]);
    const tables = { 'Cargo.toml': '[workspace]\nmembers = ["crates/a/", "crates/b"]\n\n[workspace.dependencies.a] # shared\npath = "crates/a/"\n', 'crates/a/Cargo.toml': '[package]\nname = "a"\n', 'crates/b/Cargo.toml': '[package]\nname = "b"\n\n[dependencies]\na.workspace = true\n' };
    assert.deepEqual(workspaceAt((f) => tables[f] ?? null).map((c) => [c.name, c.deps]), [['a', []], ['b', ['a']]]);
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
    const file = 'crates/engine/src/marker.rs';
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
    assert.match(r.stdout, /^warning: crates\/engine\/src\/marker\.rs:1: clippy::field_reassign_with_default field assignment outside of initializer$/m);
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
    const stamped = change({ 'crates/engine/src/marker.rs': '\n' });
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
    assert.equal(mtime('crates/engine/src/marker.rs'), meta.started);
    for (const f of ['crates/embedded/src/budget.rs', 'crates/tauri/src/lib.rs']) assert.ok(mtime(f) > meta.started, f);
    sh(repo, ['checkout', '-q', '--', 'crates/tauri/src/lib.rs']);
    write(target, META, JSON.stringify({ ...meta, sha: 'f'.repeat(40) }));
    assert.match(restore({ root: repo, target, now }).reason, /is not a commit here/);
    fs.rmSync(target, { recursive: true, force: true });
  });

  test('defect: coverage measures no workspace binary the cache held, and the saved cache keeps the build', () => {
    const steps = stepFields(read(REPO, '.github/workflows/checks.yml'));
    const run = (name) => activeLines(steps.find((s) => s.fields.get('name') === name).fields.get('run'));
    const tests = run('Rust tests');
    const at = (re) => tests.findIndex((l) => re.test(l));
    const clean = at(/^cargo llvm-cov clean --workspace$/);
    assert.ok(clean !== -1, tests.join('\n'));
    // After the instrumented target is chosen and before anything is built into it.
    assert.ok(at(/^eval "\$\(cargo llvm-cov show-env /) !== -1 && at(/^eval "\$\(cargo llvm-cov show-env /) < clean);
    assert.ok(clean < at(/^cargo test /));
    assert.deepEqual(run('Stamp Cargo cache').filter((l) => l.startsWith('cargo llvm-cov clean')), ['cargo llvm-cov clean --profraw-only']);
  });

  test('the thin path builds with the packages the tests built', () => {
    assert.deepEqual(rustArgs([]), ['test', '--locked', '-p', 'chirality-engine-tauri', '--test', 'thin_path']);
    assert.deepEqual(rustArgs(ALL).filter((a) => a !== '-p').slice(2, 2 + ALL.length), ALL);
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
