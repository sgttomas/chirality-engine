// Cases for gate-del0102.test.mjs on the gate ahead of the core crate: the
// changed product lines of the Modules carved from
// the engine, and the crate that writes the bindings. `ctx`
// gives the scratch repository, its base commit and `change` (a commit on
// the base).

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, describe, test } from 'node:test';
import { WORKSPACE, cloneRepo, runScript, sh, stubCargo, manifestFixture, write } from './gate-test-repo.mjs';
import { changedProductLines, productKind, rustModules } from './changed-lines.mjs';
import { changedCoverage } from './changed-coverage.mjs';
import { CORE_CRATE, ENGINE_CRATE, bindingsCrate, classify, workspaceAt } from './gate-route.mjs';
import { structureAt } from './native-structure.mjs';

const made = [];
// A scratch repository of `files` (path -> text), committed.
function scratch(files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'gate-precut-'));
  made.push(dir);
  for (const [file, text] of Object.entries(files)) write(dir, file, text);
  sh(dir, ['init', '-q']);
  sh(dir, ['add', '-A']);
  sh(dir, ['commit', '-q', '-m', 'base']);
  return dir;
}

const PLAIN = 'pub fn probe() -> u32 {\n    1\n}\n';
export function precutCases(ctx) {
  after(() => {
    for (const dir of made.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
  });

  describe('changed product lines include every crate Module, those carved from the engine among them', () => {
    const CARVED = { 'MOD-07': 'crates/mcp', 'MOD-08': 'crates/install', 'MOD-09': 'crates/adapters', 'MOD-10': 'crates/engine' };
    const FILES = Object.values(CARVED).map((dir) => `${dir}/src/lib.rs`).sort();

    test('every workspace crate has a Rust Module, the interface package has none', () => {
      const structure = structureAt(ctx.repo(), ctx.base());
      assert.deepEqual([...rustModules(structure)].sort(), ['MOD-01', 'MOD-02', 'MOD-04', 'MOD-07', 'MOD-08', 'MOD-09', 'MOD-10']);
      for (const f of FILES) assert.equal(productKind(structure, f), 'rust', f);
      assert.equal(productKind(structure, 'crates/adapters/tests/a.rs'), null);
    });

    test('renaming the crate directory keeps the Module and its product lines', () => {
      const dir = cloneRepo(ctx.repo());
      sh(dir, ['checkout', '-q', '--detach', ctx.base()]);
      sh(dir, ['mv', 'crates/tauri', 'crates/desktop']);
      write(dir, 'Cargo.toml', fs.readFileSync(path.join(dir, 'Cargo.toml'), 'utf8').replace('crates/tauri', 'crates/desktop'));
      write(dir, 'crates/desktop/src/precut_probe.rs', PLAIN);
      sh(dir, ['add', '-A']);
      sh(dir, ['commit', '-q', '-m', 'relocate']);
      const changed = changedProductLines({ root: dir, base: ctx.base(), head: 'HEAD', kinds: ['rust'] });
      assert.equal(changed.files.find(f => f.path === 'crates/desktop/src/precut_probe.rs')?.module, 'MOD-04');
    });

    test('a changed line in each carved crate is a changed Rust product line, so coverage and mutation see it', () => {
      const starts = new Map(FILES.map((f) => [f, sh(ctx.repo(), ['show', `${ctx.base()}:${f}`]).split('\n').length]));
      const head = ctx.change(Object.fromEntries(FILES.map((f) => [f, PLAIN])));
      const changed = changedProductLines({ root: ctx.repo(), base: ctx.base(), head, kinds: ['rust'] });
      assert.deepEqual(changed.files.map((f) => [f.path, f.module, f.lines]), FILES.map((f) => [f, Object.keys(CARVED).find((id) => f.startsWith(`${CARVED[id]}/`)), [0, 1, 2].map((i) => starts.get(f) + i)]));

      const lcov = path.join(ctx.repo(), '..', `precut-${process.pid}.lcov`);
      fs.writeFileSync(lcov, FILES.map((f) => `SF:${path.join(ctx.repo(), f)}\nDA:${starts.get(f)},1\nDA:${starts.get(f) + 1},0\nend_of_record\n`).join(''));
      try {
        const cov = changedCoverage({ root: ctx.repo(), base: ctx.base(), head, scope: 'rust', lcovRust: lcov });
        assert.equal(cov.ok, false);
        assert.deepEqual(cov.files.map((f) => [f.path, f.uncovered]).sort(), FILES.map((f) => [f, [starts.get(f) + 1]]));
      } finally {
        fs.rmSync(lcov, { force: true });
      }

      const cargo = stubCargo();
      try {
        const r = runScript('diff-mutants.mjs', ['--base', ctx.base(), '--head', head, '--root', ctx.repo(), '--rust-packages', 'stub', '--json'], ctx.repo(), cargo.env);
        assert.equal(r.status, 0, r.stdout + r.stderr);
        assert.deepEqual(JSON.parse(r.stdout).files, FILES.map((f) => `${f} (3 lines)`));
        assert.equal(cargo.calls().filter((a) => a[0] === 'mutants').length, 1);
      } finally {
        cargo.done();
      }
    });
  });

  describe('the bindings crate is the core crate once the workspace has one', () => {
    const toml = (name, deps) => `[package]\nname = "${name}"\n\n[dependencies]\n${deps.map(([n, d]) => `${n} = { path = "../${d}" }\n`).join('')}`;
    const WITH_CORE = {
      'Cargo.toml': '[workspace]\nmembers = ["crates/core", "crates/adapters", "crates/engine", "crates/tauri"]\n',
      'crates/core/Cargo.toml': toml(CORE_CRATE, []),
      'crates/adapters/Cargo.toml': toml('chirality-engine-adapters', [[CORE_CRATE, 'core']]),
      'crates/engine/Cargo.toml': toml(ENGINE_CRATE, [[CORE_CRATE, 'core'], ['chirality-engine-adapters', 'adapters']]),
      'crates/tauri/Cargo.toml': toml('chirality-engine-tauri', [[ENGINE_CRATE, 'engine']]),
      'crates/core/src/lib.rs': PLAIN,
      'crates/adapters/src/lib.rs': PLAIN,
      'crates/tauri/src/lib.rs': PLAIN,
      'crates/core/src/api.rs': PLAIN,
      'crates/engine/src/lib.rs': PLAIN,
      'packages/ui/src/engine/bindings/Event.ts': 'export type Event = { seq: number };\n',
      'packages/ui/src/engine/types.ts': 'export * from "./bindings/Event";\n',
      'packages/ui/src/testing/engine-data/text_turn.json': '{}\n',
    };
    const ALL = [CORE_CRATE, 'chirality-engine-adapters', ENGINE_CRATE, 'chirality-engine-tauri'];

    test('the engine crate writes the bindings until the workspace has the core crate, the live workspace among them', () => {
      const split = workspaceAt(manifestFixture(WITH_CORE));
      const before = workspaceAt(manifestFixture({
        'Cargo.toml': '[workspace]\nmembers = ["crates/engine"]\n',
        'crates/engine/Cargo.toml': toml(ENGINE_CRATE, []),
      }));
      assert.deepEqual(split.map((c) => c.name), ALL);
      assert.ok(!before.some((c) => c.name === CORE_CRATE));
      assert.equal(bindingsCrate(before), ENGINE_CRATE);
      assert.equal(bindingsCrate(split), CORE_CRATE);
      assert.equal(bindingsCrate(WORKSPACE), WORKSPACE.some((c) => c.name === CORE_CRATE) ? CORE_CRATE : ENGINE_CRATE);
    });

    test('a change reaching the core crate runs bindings zero-drift with it; one downstream of it does not', () => {
      const dir = scratch(WITH_CORE);
      const base = sh(dir, ['rev-parse', 'HEAD']).trim();
      const route = (file) => {
        sh(dir, ['checkout', '-q', '--detach', base]);
        fs.appendFileSync(path.join(dir, file), '\n');
        sh(dir, ['commit', '-q', '-am', file]);
        return classify({ root: dir, base, head: sh(dir, ['rev-parse', 'HEAD']).trim() });
      };
      const cases = [
        ['crates/core/src/api.rs', ALL, true],
        ['packages/ui/src/engine/bindings/Event.ts', ALL, true],
        ['packages/ui/src/engine/types.ts', ALL, true],
        ['crates/engine/src/lib.rs', [ENGINE_CRATE, 'chirality-engine-tauri'], false],
        ['packages/ui/src/testing/engine-data/text_turn.json', [ENGINE_CRATE, 'chirality-engine-tauri'], false],
      ];
      for (const [file, packages, bindings] of cases) {
        const r = route(file);
        assert.equal(r.route, 'engine', file);
        assert.deepEqual(r.rustPackages, packages, file);
        assert.equal(r.bindings, bindings, file);
        if (r.bindings) assert.ok(r.rustPackages.includes(CORE_CRATE), `${file}: export_bindings is not in the tested packages`);
      }
    });
  });
}
