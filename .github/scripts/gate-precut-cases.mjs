// Cases for gate-del0102.test.mjs on the gate ahead of the core crate: the
// core-layering check's two roots, changed product lines of the Modules
// carved from the engine, and the crate that writes the bindings. `ctx`
// gives the scratch repository, its base commit and `change` (a commit on
// the base).

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, describe, test } from 'node:test';
import { WORKSPACE, runScript, sh, stubCargo, write } from './gate-test-repo.mjs';
import { CORE_FLOOR, coreLayering } from './safety-scan.mjs';
import { changedProductLines, productKind, rustModules } from './changed-lines.mjs';
import { changedCoverage } from './changed-coverage.mjs';
import { CORE_CRATE, ENGINE_CRATE, bindingsCrate, classify } from './gate-route.mjs';
import { parseStructure } from './product-structure.mjs';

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
const USES = 'use crate::assignment::Assignments;\n';
// `n` plain modules under `root`, named m00, m01, ...
const modules = (root, n) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`${root}m${String(i).padStart(2, '0')}.rs`, PLAIN]));

// The engine crate as it stands: lib.rs wires assignment, and assignment/ and
// testkit/ name it.
const ENGINE = {
  'crates/engine/src/lib.rs': `${USES}mod assignment;\n`,
  'crates/engine/src/assignment/mod.rs': USES,
  'crates/engine/src/testkit/mod.rs': USES,
  ...modules('crates/engine/src/', CORE_FLOOR),
};
// The core crate once it exists: lib.rs and 15 modules make the floor.
const CORE = { 'crates/core/src/lib.rs': 'pub mod m00;\n', 'crates/core/src/testkit/mod.rs': USES, ...modules('crates/core/src/', CORE_FLOOR - 1) };

function scan(files) {
  const r = runScript('safety-scan.mjs', [], scratch(files));
  return { status: r.status, out: r.stdout + r.stderr };
}

export function precutCases(ctx) {
  after(() => {
    for (const dir of made.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
  });

  describe('the core-layering check holds the floor on crates/engine/src/ until crates/core/src/ exists, then on crates/core/src/', () => {
    test('the root follows the tracked Rust files of crates/core/src/', () => {
      assert.equal(coreLayering(Object.keys(ENGINE)).root, 'crates/engine/src/');
      assert.equal(coreLayering([...Object.keys(ENGINE), 'crates/core/README.md']).root, 'crates/engine/src/');
      const core = coreLayering([...Object.keys(ENGINE), ...Object.keys(CORE)]);
      assert.equal(core.root, 'crates/core/src/');
      assert.ok(core.isCore('crates/core/src/lib.rs'));
      for (const f of ['crates/core/src/testkit/mod.rs', 'crates/engine/src/m00.rs', 'crates/core/src/notes.md']) assert.ok(!core.isCore(f), f);
      assert.equal(CORE_FLOOR, 16);
    });

    test('before: engine modules are held, lib.rs, assignment/ and testkit/ are not', () => {
      const r = scan(ENGINE);
      assert.equal(r.status, 0, r.out);
      assert.match(r.out, /^safety-scan: ok \(\d+ tracked files, 16 core modules checked in crates\/engine\/src\//m);
    });

    test('before: fewer than 16 engine modules fails', () => {
      const files = { ...ENGINE };
      delete files['crates/engine/src/m15.rs'];
      const r = scan(files);
      assert.equal(r.status, 1, r.out);
      assert.match(r.out, /core-layering check: expected at least 16 core modules in crates\/engine\/src\/, checked 15$/m);
    });

    test('before: an engine module naming assignment fails', () => {
      const r = scan({ ...ENGINE, 'crates/engine/src/m03.rs': `${USES}${PLAIN}` });
      assert.equal(r.status, 1, r.out);
      assert.match(r.out, /^\s*- crates\/engine\/src\/m03\.rs:1: core module imports /m);
    });

    test('after: core modules, lib.rs among them, are held; the engine assembly is not', () => {
      const r = scan({ ...ENGINE, ...CORE, 'crates/engine/src/m03.rs': `${USES}${PLAIN}` });
      assert.equal(r.status, 0, r.out);
      assert.match(r.out, /^safety-scan: ok \(\d+ tracked files, 16 core modules checked in crates\/core\/src\//m);
    });

    test('after: fewer than 16 core modules fails, however many the engine has', () => {
      const files = { ...ENGINE, ...CORE };
      delete files['crates/core/src/m14.rs'];
      const r = scan(files);
      assert.equal(r.status, 1, r.out);
      assert.match(r.out, /core-layering check: expected at least 16 core modules in crates\/core\/src\/, checked 15$/m);
    });

    test('after: crates/core/src/lib.rs or a core module naming assignment fails', () => {
      for (const file of ['crates/core/src/lib.rs', 'crates/core/src/m07.rs']) {
        const r = scan({ ...ENGINE, ...CORE, [file]: `${USES}${CORE[file]}` });
        assert.equal(r.status, 1, r.out);
        assert.match(r.out, new RegExp(`^\\s*- ${file.replace(/[./]/g, '\\$&')}:1: core module imports `, 'm'), file);
      }
    });
  });

  describe('changed product lines include every crate Module, those carved from the engine among them', () => {
    const CARVED = { 'MOD-07': 'crates/mcp', 'MOD-08': 'crates/install', 'MOD-09': 'crates/adapters', 'MOD-10': 'crates/engine' };
    const row = (id, locations) => `| ${id} | ${id} | - | - | PKG-02 | - | Rust library | exists | yes | ${locations} | - |`;
    const STRUCTURE = [
      '### Modules, in dependency order',
      '',
      '| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Locations | Notes |',
      '|---|---|---|---|---|---|---|---|---|---|---|',
      '| MOD-06 | Runtimes | - | - | PKG-04 | - | Separate processes | external | yes | - | - |',
      row('MOD-01', '`crates/anchor` `crates/embedded` `!crates/embedded/tests`'),
      row('MOD-02', '`crates/core`'),
      row('MOD-05', '`packages/ui`'),
      ...Object.entries(CARVED).map(([id, dir]) => row(id, `\`${dir}\``)),
      '',
      '### Outside the product partition',
      '',
      '| Root | What it is |',
      '|---|---|',
      '| (top-level files) | - |',
      '| `.github` | - |',
      '| `execution` | - |',
      '',
      '### Recorded departures from dependency order',
      '',
      '| From | To | Path | Reason |',
      '|---|---|---|---|',
      '',
      '## 2. Interface Register',
      '',
      '| InterfaceID | ProviderModuleID | DefinedBy | Notes |',
      '|---|---|---|---|',
      '',
    ].join('\n');
    const FILES = Object.values(CARVED).map((dir) => `${dir}/src/precut_probe.rs`).sort();

    test('the Rust Modules are those whose Locations name a crate', () => {
      const { structure, problems } = parseStructure(STRUCTURE);
      assert.deepEqual(problems, []);
      assert.deepEqual([...rustModules(structure)].sort(), ['MOD-01', 'MOD-02', 'MOD-07', 'MOD-08', 'MOD-09', 'MOD-10']);
      for (const f of FILES) assert.equal(productKind(structure, f), 'rust', f);
      assert.equal(productKind(structure, 'crates/embedded/tests/a.rs'), null);
    });

    test('a changed line in each carved crate is a changed Rust product line, so coverage and mutation see it', () => {
      const head = ctx.change({ 'execution/PRODUCT_STRUCTURE.md': () => STRUCTURE, ...Object.fromEntries(FILES.map((f) => [f, () => PLAIN])) });
      const changed = changedProductLines({ root: ctx.repo(), base: ctx.base(), head, kinds: ['rust'] });
      assert.deepEqual(changed.files.map((f) => [f.path, f.module, f.lines]), FILES.map((f) => [f, Object.keys(CARVED).find((id) => f.startsWith(`${CARVED[id]}/`)), [1, 2, 3]]));

      const lcov = path.join(ctx.repo(), '..', `precut-${process.pid}.lcov`);
      fs.writeFileSync(lcov, FILES.map((f) => `SF:${path.join(ctx.repo(), f)}\nDA:1,1\nDA:2,0\nend_of_record\n`).join(''));
      try {
        const cov = changedCoverage({ root: ctx.repo(), base: ctx.base(), head, scope: 'rust', lcovRust: lcov });
        assert.equal(cov.ok, false);
        assert.deepEqual(cov.files.map((f) => [f.path, f.uncovered]).sort(), FILES.map((f) => [f, [2]]));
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
      'crates/core/src/api.rs': PLAIN,
      'crates/engine/src/lib.rs': PLAIN,
      'packages/ui/src/engine/bindings/Event.ts': 'export type Event = { seq: number };\n',
      'packages/ui/src/engine/types.ts': 'export * from "./bindings/Event";\n',
      'packages/ui/src/testing/engine-data/text_turn.json': '{}\n',
    };
    const ALL = [CORE_CRATE, 'chirality-engine-adapters', ENGINE_CRATE, 'chirality-engine-tauri'];

    test('the live workspace has no core crate, so the engine crate writes the bindings', () => {
      assert.ok(!WORKSPACE.some((c) => c.name === CORE_CRATE));
      assert.equal(bindingsCrate(WORKSPACE), ENGINE_CRATE);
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
