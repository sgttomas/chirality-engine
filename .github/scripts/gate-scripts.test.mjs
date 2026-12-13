// Self-tests of the boundary check and PR router:
//   node --test .github/scripts/gate-scripts.test.mjs
// Boundary check and the safety scan here; router cases in gate-router-cases.mjs.

import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { runBoundaryCheck } from './boundary-check.mjs';
import { parseStructure, splitRow, tokenMatches } from './product-structure.mjs';
import { importSpecifiers, stringLiterals } from './js-imports.mjs';
import { cargoCrates } from './native-structure.mjs';
import {
  REPO,
  append,
  cleanup,
  cloneRepo,
  makeBaseRepo,
  read,
  replaceOnce,
  runScript,
  stage,
  write,
  manifestFixture,
} from './gate-test-repo.mjs';
import { routerCases } from './gate-router-cases.mjs';

const STRUCTURE = 'execution/PRODUCT_STRUCTURE.md';
function departure(d, from, to, file) {
  const header = '| From | To | Path | Reason |\n|---|---|---|---|';
  replaceOnce(d, STRUCTURE, header, `${header}\n| ${from} | ${to} | \`${file}\` | Test dependency |`);
}

let base;

before(() => {
  base = makeBaseRepo();
});
after(cleanup);

function broken(edit) {
  const dir = cloneRepo(base);
  edit(dir);
  stage(dir);
  return runBoundaryCheck(dir);
}

function assertFails(result, rule, pattern) {
  assert.equal(result.ok, false, 'check passed on a broken copy');
  const hit = result.problems.find((p) => p.rule === rule && pattern.test(p.message));
  assert.ok(hit, `no ${rule} problem matching ${pattern}; got:\n${result.problems.map((p) => `${p.rule}: ${p.message}`).join('\n')}`);
}

describe('AC-001 the check passes on the repository as it stands', () => {
  test('working tree: every dependency follows the declared order', () => {
    const result = runBoundaryCheck(REPO);
    assert.deepEqual(result.problems, []);
    assert.deepEqual(result.departures, []);
  });

  test('CLI on a committed copy prints the summary and exits 0', () => {
    const r = runScript('boundary-check.mjs', ['--root', base]);
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout.trim(), /^boundary-check: ok \(\d+ tracked files, \d+ Modules, \d+ outside roots, no departures applied\)$/);
  });

  test('a departure cannot excuse a crate dependency', () => {
    const r = broken((d) => {
      append(d, 'crates/tauri/Cargo.toml', '\n[build-dependencies]\nprobe = { package = "chirality-engine-anchor", path = "../anchor" }\n');
      departure(d, 'MOD-04', 'MOD-01', 'crates/tauri/Cargo.toml');
    });
    assertFails(r, 'REQ-004', /departures are not permitted/);
    assertFails(r, 'REQ-004', /MOD-04 .* -> MOD-01 .* by build dependency/);
  });
});

describe('AC-002 each rule broken on a scratch copy fails naming that rule', () => {
  test('REQ-001 malformed row', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| MOD-01 | Anchor & Verified Launch |', '| MOD-01 |'));
    assertFails(r, 'REQ-001', /malformed row/);
  });

  test('REQ-001 missing column', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| Root | What it is |', '| Roots | What it is |'));
    assertFails(r, 'REQ-001', /lacks column Root/);
  });

  test('REQ-001 unknown MOD-NN in DependsOn, From and To', () => {
    const r = broken((d) => {
      replaceOnce(d, STRUCTURE, '| MOD-02, MOD-04 |', '| MOD-02, MOD-04, MOD-91 |');
      departure(d, 'MOD-92', 'MOD-93', 'crates/engine/src/lib.rs');
    });
    assertFails(r, 'REQ-001', /DependsOn: unknown Module MOD-91/);
    assertFails(r, 'REQ-001', /From: unknown Module MOD-92/);
    assertFails(r, 'REQ-001', /To: unknown Module MOD-93/);
  });

  test('REQ-001 path tokens that match no tracked file', () => {
    const r = broken((d) => {
      replaceOnce(d, STRUCTURE, '| `chirality-engine-tauri` |', '| `missing-crate` |');
      replaceOnce(d, STRUCTURE, '| `.github` |', '| `.gitlab` |');
      replaceOnce(d, STRUCTURE, '`crates/anchor/src/lib.rs`', '`crates/anchor/src/lib_gone.rs`');
      replaceOnce(d, STRUCTURE, 'Routed with: `crates/core/src/api.rs`', 'Routed with: `crates/core/src/api_gone.rs`');
    });
    assertFails(r, 'REQ-001', /MOD-04: expected one unclaimed build package missing-crate/);
    assertFails(r, 'REQ-001', /outside Root: path token `\.gitlab` matches no tracked file/);
    assertFails(r, 'REQ-001', /IF-01 DefinedBy: path token `crates\/anchor\/src\/lib_gone\.rs`/);
    assertFails(r, 'REQ-001', /IF-03 Routed with: path token `crates\/core\/src\/api_gone\.rs`/);
  });

  test('REQ-001 departure Path that is not a tracked file', () => {
    const r = broken((d) => departure(d, 'MOD-02', 'MOD-04', 'crates/engine/src'));
    assertFails(r, 'REQ-001', /departure Path: `crates\/engine\/src` is not a tracked file/);
  });

  test('REQ-002 orphan file', () => {
    const r = broken((d) => write(d, 'crates/orphan/notes.txt', 'x\n'));
    assertFails(r, 'REQ-002', /^crates\/orphan\/notes\.txt: no home/);
  });

  test('REQ-002 file with two homes', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| `docs` | Design documents |', '| `docs` | Design documents |\n| `crates/core/src/engine.rs` | Twice |'));
    assertFails(r, 'REQ-002', /^crates\/core\/src\/engine\.rs: 2 homes \(MOD-02, outside root crates\/core\/src\/engine\.rs\)/);
  });

  test('REQ-002 an unpacked UI file needs an outside root', () => {
    const r = broken((d) => write(d, 'packages/ui/unshipped.ts', 'export const n=0;\n'));
    assertFails(r, 'REQ-002', /unshipped.ts: no home/);
  });

  test('REQ-002 a packed file cannot be set outside', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| `docs` | Design documents |', '| `docs` | Design documents |\n| `packages/ui/src/index.ts` | conflict |'));
    assertFails(r, 'REQ-002', /index.ts: 2 homes/);
  });

  test('REQ-003 DependsOn cycle', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| PKG-03 | MOD-06 | Rust library |', '| PKG-03 | MOD-06, MOD-04 | Rust library |'));
    assertFails(r, 'REQ-003', /DependsOn cycle: .*MOD-01.*MOD-04/);
  });

  test('REQ-003 Module listed before one it depends on', () => {
    const r = broken((d) => {
      const lines = read(d, STRUCTURE).split('\n');
      const i4 = lines.findIndex((l) => l.startsWith('| MOD-04 |'));
      const i5 = lines.findIndex((l) => l.startsWith('| MOD-05 |'));
      [lines[i4], lines[i5]] = [lines[i5], lines[i4]];
      write(d, STRUCTURE, lines.join('\n'));
    });
    assertFails(r, 'REQ-003', /MOD-05 is listed before MOD-04, which it depends on/);
    assert.ok(!r.problems.some((p) => /cycle/.test(p.message)), 'an order break is not a cycle');
  });

  for (const [kind, section] of [['normal', 'dependencies'], ['build', 'build-dependencies'], ['dev', 'dev-dependencies']]) {
    test('REQ-004 renamed, target-specific ' + kind + ' dependency', () => {
      const r = broken((d) => {
        append(d, 'crates/anchor/Cargo.toml', `\n[target.'cfg(all(unix))'.${section}]\nprobe = { package = "chirality-engine-core", path = "../core" }\n`);
      });
      if (kind === 'dev') assert.deepEqual(r.problems, []);
      else assertFails(r, 'REQ-004', /MOD-01 .* -> MOD-02 .*chirality-engine-core/);
    });
  }

  test('REQ-001 two Modules cannot claim the same build package', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| `chirality-engine-tauri` |', '| `chirality-engine-core` |'));
    assertFails(r, 'REQ-001', /MOD-04: expected one unclaimed build package chirality-engine-core/);
    assertFails(r, 'REQ-001', /no Module claims chirality-engine-tauri/);
  });

  test('REQ-005 generated bindings imported outside the barrel', () => {
    const r = broken((d) => {
      write(d, 'packages/ui/src/state/leak.ts', 'import type { Event } from "../engine/bindings/Event";\nexport type E = Event;\n');
      write(d, 'packages/ui/src/ui/leak2.tsx', 'export const load = () => import(\'@chirality/engine-ui/src/engine/bindings/Item\');\n');
    });
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/state\/leak\.ts:1: imports the generated bindings \("\.\.\/engine\/bindings\/Event"\)/);
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/leak2\.tsx:1: imports the generated bindings/);
  });

  test('REQ-005 engine: command named outside commands.ts', () => {
    const r = broken((d) => write(d, 'packages/ui/src/state/direct.ts', 'export const call = (n: string) => `engine:${n}`;\nexport const start = "engine:start_thread";\n'));
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/state\/direct\.ts:1: names an engine: command/);
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/state\/direct\.ts:2: names an engine: command \("engine:start_thread"\)/);
  });

  test('REQ-005 TSX: commands and imports after JSX closing and self-closing tags', () => {
    const r = broken((d) => {
      write(d, 'packages/ui/src/ui/Bypass1.tsx', 'export const X = () => <div><span>hi</span><button onClick={() => invoke("engine:start_thread")} /></div>;\n');
      write(d, 'packages/ui/src/ui/Bypass2.tsx', 'export const X = () => <div><span>hi</span><button onClick={() => import("../engine/bindings/Event")} /></div>;\n');
      write(d, 'packages/ui/src/ui/Bypass3.tsx', 'export const X = ({ a }: any) => <><Foo x={a}/>{invoke("engine:start_thread")}</>;\n');
    });
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/Bypass1\.tsx:1: names an engine: command \("engine:start_thread"\)/);
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/Bypass2\.tsx:1: imports the generated bindings \("\.\.\/engine\/bindings\/Event"\)/);
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/Bypass3\.tsx:1: names an engine: command \("engine:start_thread"\)/);
  });

  test('REQ-005 TSX: lines reported exactly after multi-line JSX', () => {
    const r = broken((d) => write(d, 'packages/ui/src/ui/Lines.tsx', [
      'export const X = () => (',
      '  <div>',
      '    <span>a</span>',
      '    <p>b</p>',
      '    <Foo x={1}/>',
      '  </div>',
      ');',
      'export const c = "engine:start_thread";',
      'export const load = () => import("../engine/bindings/Event");',
    ].join('\n') + '\n'));
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/Lines\.tsx:8: names an engine: command/);
    assertFails(r, 'REQ-005', /^packages\/ui\/src\/ui\/Lines\.tsx:9: imports the generated bindings/);
  });

  test('REQ-001 an Interface row without its leading |', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| IF-08 | MOD-05 |', 'IF-08 | MOD-05 |'));
    assertFails(r, 'REQ-001', /table under "## 2\. Interface Register" continues with a line that is not a row/);
  });

  test('REQ-001 DefinedBy with two backticked tokens', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| `packages/ui/package.json` | versioned |', '| `packages/ui/package.json` `packages/ui/gone.json` | versioned |'));
    assertFails(r, 'REQ-001', /DefinedBy: expected exactly one backticked token/);
  });

  test('REQ-004 Cargo workspace = true dependency against DependsOn', () => {
    const r = broken((d) => {
      append(d, 'Cargo.toml', '\n[workspace.dependencies.chirality-engine]\npath = "crates/engine"\n');
      replaceOnce(d, 'crates/tauri/Cargo.toml', 'chirality-engine = { path = "../engine" }', 'chirality-engine = { workspace = true }');
      replaceOnce(d, STRUCTURE, '| PKG-07 | MOD-10 | Rust / Tauri', '| PKG-07 | - | Rust / Tauri');
    });
    assertFails(r, 'REQ-004', /MOD-04 .* -> MOD-10 .*chirality-engine/);
  });

  test('REQ-004 a Cargo path with a trailing slash names the same crate', () => {
    const r = broken((d) => replaceOnce(d, 'crates/tauri/Cargo.toml', '{ path = "../engine" }', '{ path = "../engine/" }'));
    assert.deepEqual(r.problems, []);
  });

  test('REQ-004 interface imports of IF-03 need its provider in MOD-05 DependsOn', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| MOD-02, MOD-04 |', '| MOD-04 |'));
    assertFails(r, 'REQ-004', /^packages\/ui\/src\/engine\/types\.ts:\d+: MOD-05 -> MOD-02 by import "\.\/bindings\/\w+" of IF-03/);
  });

  test('REQ-004 interface engine: commands need IF-07\'s provider in MOD-05 DependsOn', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '| MOD-02, MOD-04 |', '| MOD-02 |'));
    assertFails(r, 'REQ-004', /^packages\/ui\/src\/engine\/commands\.ts:\d+: MOD-05 -> MOD-04 by IF-07 command "engine:[^"]*"/);
  });

  test('REQ-005 path no Interface names', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, ' `packages/ui/src/engine/commands.ts` |', ' |'));
    assertFails(r, 'REQ-005', /packages\/ui\/src\/engine\/commands\.ts \(commands\) is not named by any Interface/);
  });

  test('CLI exits non-zero naming each broken rule', () => {
    const dir = cloneRepo(base);
    write(dir, 'crates/orphan/notes.txt', 'x\n');
    replaceOnce(dir, STRUCTURE, '| PKG-07 | MOD-10 | Rust / Tauri', '| PKG-07 | - | Rust / Tauri');
    stage(dir);
    const r = runScript('boundary-check.mjs', ['--root', dir]);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /^boundary-check failed:\n/);
    assert.match(r.stderr, /  - REQ-002: crates\/orphan\/notes\.txt: no home/);
    assert.match(r.stderr, /  - REQ-004: .*MOD-04 .* -> MOD-10/);
  });
});

describe('safety scan', () => {
  test('the safety scan passes on the repository', () => {
    const scan = runScript('safety-scan.mjs', []);
    assert.equal(scan.status, 0, scan.stderr);
    assert.match(scan.stdout, /^safety-scan: ok/);
  });
});

describe('parsing units', () => {
  test('table rows keep | inside backticks', () => {
    assert.deepEqual(splitRow('| a | `x|y` | c |'), ['a', '`x|y`', 'c']);
    assert.equal(splitRow('| a | `open |'), null);
  });

  test('path tokens, globs and top-level files', () => {
    assert.ok(tokenMatches('crates/engine', 'crates/engine/src/lib.rs'));
    assert.ok(!tokenMatches('crates/engine', 'crates/engine-x/a.rs'));
    assert.ok(tokenMatches('packages/ui/src/**/*.test.ts', 'packages/ui/src/a.test.ts'));
    assert.ok(tokenMatches('packages/ui/src/**/*.test.ts', 'packages/ui/src/x/y/a.test.ts'));
    assert.ok(!tokenMatches('packages/ui/src/**/*.test.ts', 'packages/ui/src/x/a.test.tsx'));
    assert.ok(tokenMatches('(top-level files)', 'README.md'));
    assert.ok(!tokenMatches('(top-level files)', 'docs/a.md'));
  });

  test('the structure at head parses with external definers and Routed with', () => {
    const { structure, problems } = parseStructure(read(REPO, STRUCTURE));
    assert.deepEqual(problems, []);
    assert.deepEqual(structure.modules.map((m) => m.id), ['MOD-06', 'MOD-01', 'MOD-02', 'MOD-07', 'MOD-09', 'MOD-08', 'MOD-10', 'MOD-04', 'MOD-05']);
    const ids = structure.interfaces.map((f) => f.id);
    assert.equal(new Set(ids).size, ids.length);
    const ext = Object.fromEntries(structure.interfaces.filter((f) => f.definedBy?.external).map((f) => [f.id, f.definedBy.external]));
    assert.deepEqual(ext, { 'IF-09': 'external:codex-0.174.0', 'IF-11': 'external:agy-1.5.22', 'IF-12': 'external:claude-code-2.1.337', 'IF-15': 'external:claude-code-2.1.337' });
  });

  test('imports: static, re-export, dynamic, require; not strings, comments or templates', () => {
    const src = [
      'import a from "./a";',
      "export { b } from './b';",
      'const c = await import("./c");',
      'const d = require("./d");',
      'import "./e";',
      '// import x from "./no1";',
      'const t = `export type { X } from "./no2";`;',
      'const r = /from "no3"/;',
      'const s = "import y from \'./no4\'";',
    ].join('\n');
    assert.deepEqual(importSpecifiers(src).map((i) => i.specifier), ['./a', './b', './c', './d', './e']);
  });

  test('string literals carry their line', () => {
    assert.deepEqual(stringLiterals('const a = 1;\n// "engine:x"\nconst b = "engine:y";').map((s) => [s.value, s.line]), [['engine:y', 3]]);
  });

  test('a slash with no closing slash on its line is not a regular expression', () => {
    const src = 'const a = <p>\n</p>;\nconst b = f(1,\n  / 2);\nconst r = s.split(/>/);\nconst c = "engine:y";';
    assert.deepEqual(stringLiterals(src).map((s) => [s.value, s.line]), [['engine:y', 6]]);
  });

  test('Cargo resolves inline, dotted, table, inherited, target and development dependencies', () => {
    const names = ['a','b','c','d','e','f','consumer'];
    const files = { 'Cargo.toml': '[workspace]\nmembers=["crates/*"]\n[workspace.dependencies.f]\npath="crates/f"\n' };
    for (const name of names) files[`crates/${name}/Cargo.toml`] = `[package]\nname="${name}"\n`;
    files['crates/consumer/Cargo.toml'] += [
      '[dependencies]', 'a = { path = "../a" }', 'b.path = "../b"', 'f.workspace = true',
      '[dependencies.c]', 'path = "../c"', "[target.'cfg(unix)'.dependencies]",
      'd = { path = "../d" }', '[dev-dependencies]', 'e = { path = "../e" }',
    ].join('\n');
    const pkg = cargoCrates(manifestFixture(files)).find((c) => c.name === 'consumer');
    assert.deepEqual(pkg.edges.filter((d) => d.kind !== 'dev').map((d) => d.dir).sort(), ['crates/a','crates/b','crates/c','crates/d','crates/f']);
    assert.deepEqual(pkg.edges.filter((d) => d.kind === 'dev').map((d) => d.dir), ['crates/e']);
  });
});

describe('router', () => {
  routerCases(() => base);
});
