// Self-tests of the boundary check and PR router:
//   node --test .github/scripts/gate-scripts.test.mjs
// Boundary check and the safety scan here; router cases in gate-router-cases.mjs.

import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { runBoundaryCheck } from './boundary-check.mjs';
import { parseStructure, splitRow, tokenMatches } from './product-structure.mjs';
import { importSpecifiers, stringLiterals } from './js-imports.mjs';
import { cargoDependencies } from './dependency-rules.mjs';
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
} from './gate-test-repo.mjs';
import { routerCases } from './gate-router-cases.mjs';

const STRUCTURE = 'execution/PRODUCT_STRUCTURE.md';
const PROBE = 'crates/core/src/probe/mod.rs';
const USER = 'crates/core/src/probe_user.rs';

// Split the test crate only in scratch copies. The live core is one Module.
function carveCore(d) {
  replaceOnce(d, STRUCTURE, '| PKG-02 | - | Rust library (host process) | exists | yes | `crates/core` |', '| PKG-02 | - | Rust library (host process) | exists | yes | `crates/core` `!crates/core/src/probe` |');
  // Every Module that depends on the core's crate depends on the probe too, so the fixture is valid whole.
  const lines = read(d, STRUCTURE).split('\n').map((l) => {
    const cells = /^\| MOD-(07|08|09|10) \|/.test(l) ? splitRow(l) : null;
    if (!cells) return l;
    cells[5] = `${cells[5]}, MOD-11`;
    return `| ${cells.join(' | ')} |`;
  });
  const at = lines.findIndex((l) => l.startsWith('| MOD-02 |'));
  lines.splice(at + 1, 0, '| MOD-11 | Probe | - | - | PKG-02 | - | Rust submodule (host process) | exists | no | `crates/core/src/probe` | - |');
  write(d, STRUCTURE, lines.join('\n'));
  write(d, PROBE, 'pub struct Probe;\n');
  write(d, USER, 'pub fn probe_user() {}\n');
}

function departure(d, from, to, file) {
  const header = '| From | To | Path | Reason |\n|---|---|---|---|';
  replaceOnce(d, STRUCTURE, header, `${header}\n| ${from} | ${to} | \`${file}\` | Test dependency |`);
}

function useProbe(d, imports = 'use crate::probe::Probe;') {
  carveCore(d);
  append(d, USER, `\n${imports}\n`);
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

  test('CLI names the file and dependency covered by a recorded departure', () => {
    const dir = cloneRepo(base);
    useProbe(dir);
    departure(dir, 'MOD-02', 'MOD-11', USER);
    stage(dir);
    const r = runScript('boundary-check.mjs', ['--root', dir]);
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout.trim(), /, 1 departure applied: crates\/core\/src\/probe_user\.rs \(MOD-02 -> MOD-11, 1 references\)\)$/);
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
      replaceOnce(d, STRUCTURE, '`crates/tauri` `!crates/tauri/tests`', '`crates/tauri` `crates/tauri-gone` `!crates/tauri/tests`');
      replaceOnce(d, STRUCTURE, '| `.github` |', '| `.gitlab` |');
      replaceOnce(d, STRUCTURE, '`crates/anchor/src/lib.rs`', '`crates/anchor/src/lib_gone.rs`');
      replaceOnce(d, STRUCTURE, 'Routed with: `crates/core/src/api.rs`', 'Routed with: `crates/core/src/api_gone.rs`');
    });
    assertFails(r, 'REQ-001', /Locations: path token `crates\/tauri-gone` matches no tracked file/);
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

  test('REQ-002 exclusion set nowhere else', () => {
    const r = broken((d) => replaceOnce(d, STRUCTURE, '`crates/core` | Crate', '`crates/core` `!crates/core/src/engine.rs` | Crate'));
    assertFails(r, 'REQ-002', /MOD-02 exclusion `!crates\/core\/src\/engine\.rs` is neither an outside root nor another Module's included token/);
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

  test('REQ-004 Cargo dependency against the order', () => {
    const r = broken((d) => {
      carveCore(d);
      replaceOnce(d, 'crates/anchor/Cargo.toml', '[dependencies]\n', '[dependencies]\nchirality-engine-core = { path = "../core" }\n');
    });
    assertFails(r, 'REQ-004', /crates\/anchor\/Cargo\.toml:\d+: MOD-01 -> MOD-02 by Cargo dependency chirality-engine-core/);
    assertFails(r, 'REQ-004', /MOD-01 -> MOD-11 by Cargo dependency chirality-engine-core/);
  });

  test('REQ-004 Rust path against the order', () => {
    const r = broken((d) => useProbe(d));
    assertFails(r, 'REQ-004', /crates\/core\/src\/probe_user\.rs:\d+: MOD-02 -> MOD-11 by Rust path crate::probe::Probe/);
  });

  test('REQ-004 a departure excuses only its recorded file', () => {
    const withDeparture = (file) => broken((d) => {
      useProbe(d);
      departure(d, 'MOD-02', 'MOD-11', file);
    });
    const allowed = withDeparture(USER);
    assert.deepEqual(allowed.problems, []);
    assert.deepEqual(allowed.departures, [`${USER} (MOD-02 -> MOD-11, 1 references)`]);
    const wrong = withDeparture('crates/core/src/engine.rs');
    assertFails(wrong, 'REQ-004', /^crates\/core\/src\/probe_user\.rs:\d+: MOD-02 -> MOD-11/);
    assertFails(wrong, 'REQ-004', /departure MOD-02 -> MOD-11 at `crates\/core\/src\/engine\.rs` excuses no dependency/);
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
    assertFails(r, 'REQ-004', /^crates\/tauri\/Cargo\.toml:\d+: MOD-04 -> MOD-10 by Cargo dependency chirality-engine \(crates\/engine\)/);
  });

  test('REQ-004 a Cargo path with a trailing slash names the same crate', () => {
    const r = broken((d) => replaceOnce(d, 'crates/tauri/Cargo.toml', '{ path = "../engine" }', '{ path = "../engine/" }'));
    assert.deepEqual(r.problems, []);
  });

  test('REQ-004 Rust path through an alias of the crate root', () => {
    const r = broken((d) => useProbe(d, 'use crate as root;\nuse root::probe::Probe;'));
    assertFails(r, 'REQ-004', /crates\/core\/src\/probe_user\.rs:\d+: MOD-02 -> MOD-11 by Rust path root::probe::Probe/);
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
    useProbe(dir);
    stage(dir);
    const r = runScript('boundary-check.mjs', ['--root', dir]);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /^boundary-check failed:\n/);
    assert.match(r.stderr, /  - REQ-002: crates\/orphan\/notes\.txt: no home/);
    assert.match(r.stderr, /  - REQ-004: crates\/core\/src\/probe_user\.rs:\d+: MOD-02 -> MOD-11/);
  });
});

describe('REQ-004 Rust paths into a Module carved inside a crate', () => {
  // A probe Module carved out of crates/core: each case is appended to a core
  // file of MOD-02, which does not depend on it; `fails` is the boundary verdict.
  const cases = [
    { name: 'forbidden use', file: USER, text: 'use crate::probe::Probe;', fails: true },
    { name: 'aliased use', file: USER, text: 'use crate::probe as r#a;', fails: true },
    { name: 'raw identifier use', file: USER, text: 'use crate::r#probe::Probe;', fails: true },
    { name: 'nested use', file: USER, text: 'use crate::{session, probe::{Probe}};', fails: true },
    { name: 'super use', file: USER, text: 'use super::probe;', fails: true },
    { name: 'qualified path', file: USER, text: 'fn f() { let _ = crate::probe::Probe; }', fails: true },
    { name: 'bare path', file: USER, text: 'fn f() { let _ = probe::Probe; }', fails: true },
    { name: 'crate root alias', file: USER, text: 'use crate as root;\nuse root::probe::Probe;', fails: true },
    { name: 'alias of an alias', file: USER, text: 'use crate::{self as root};\nuse root as top;\nuse top::{probe::Probe};', fails: true },
    { name: 'extern crate self alias', file: USER, text: 'extern crate self as me;\nuse me::probe;', fails: true },
    { name: 'alias of a sibling module', file: USER, text: 'use crate::session as root;\nuse root::probe_count;', fails: false },
    { name: 'string mention', file: USER, text: 'const S: &str = "crate::probe::Probe";', fails: false },
    { name: 'raw string mention', file: USER, text: 'const S: &str = r#"use crate::probe;"#;', fails: false },
    { name: 'line comment', file: USER, text: '// Never names crate::probe::Probe.', fails: false },
    { name: 'block comment', file: USER, text: '/* crate::probe::X /* nested */ probe:: */', fails: false },
    { name: 'alias named as the module', file: USER, text: 'use crate::session as probe;', fails: false },
    { name: 'similar identifier', file: USER, text: 'fn probe_count() -> usize { 0 }', fails: false },
    { name: 'the carved Module names itself', file: PROBE, text: 'use crate::probe::Probe as Again;', fails: false },
  ];
  for (const c of cases) {
    test(`${c.name}: ${c.fails ? 'fails' : 'passes'}`, () => {
      const check = broken((d) => {
        carveCore(d);
        append(d, c.file, `\n${c.text}\n`);
      });
      const crossing = check.problems.filter((p) => p.rule === 'REQ-004' && p.message.startsWith(c.file));
      assert.equal(crossing.length > 0, c.fails, check.problems.map((p) => `${p.rule}: ${p.message}`).join('\n'));
      assert.equal(check.ok, !c.fails, check.problems.map((p) => `${p.rule}: ${p.message}`).join('\n'));
    });
  }

  test('carved and untouched, the fixture passes whole', () => {
    const check = broken(carveCore);
    assert.deepEqual(check.problems, []);
    assert.equal(check.ok, true);
  });
});

describe('REQ-004 a Module carved inside a crate with a root outside every Module', () => {
  // A probe Module carved out of crates/engine, whose testkit is outside every Module.
  const PROBE = 'crates/engine/src/probe/mod.rs';
  const carve = (d) => {
    replaceOnce(d, STRUCTURE, '`crates/engine` `!crates/engine/src/testkit` `!crates/engine/fixtures` |', '`crates/engine` `!crates/engine/src/testkit` `!crates/engine/fixtures` `!crates/engine/src/probe` |');
    const lines = read(d, STRUCTURE).split('\n').map((l) => {
      const cells = /^\| MOD-04 \|/.test(l) ? splitRow(l) : null;
      if (!cells) return l;
      cells[5] = `${cells[5]}, MOD-11`;
      return `| ${cells.join(' | ')} |`;
    });
    const at = lines.findIndex((l) => l.startsWith('| MOD-10 |'));
    lines.splice(at + 1, 0, '| MOD-11 | Probe | - | - | PKG-02 | - | Rust submodule (host process) | exists | no | `crates/engine/src/probe` | - |');
    write(d, STRUCTURE, lines.join('\n'));
    write(d, PROBE, 'pub struct Probe;\n');
  };
  const cases = [
    { name: 'from the Module the probe was carved out of', file: 'crates/engine/src/managed.rs', fails: true },
    { name: 'from the testkit, outside every Module', file: 'crates/engine/src/testkit/mod.rs', fails: false },
  ];
  for (const c of cases) {
    test(`${c.name}: ${c.fails ? 'fails' : 'passes'}`, () => {
      const check = broken((d) => {
        carve(d);
        append(d, c.file, '\nuse crate::probe::Probe;\n');
      });
      const crossing = check.problems.filter((p) => p.rule === 'REQ-004' && p.message.startsWith(c.file));
      assert.equal(crossing.length > 0, c.fails, check.problems.map((p) => `${p.rule}: ${p.message}`).join('\n'));
      assert.equal(check.ok, !c.fails, check.problems.map((p) => `${p.rule}: ${p.message}`).join('\n'));
    });
  }

  test('carved and untouched, the fixture passes whole', () => {
    const check = broken(carve);
    assert.deepEqual(check.problems, []);
  });
});

describe('the safety scan', () => {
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

  test('cargo path dependencies: inline, dotted, table and target forms; not dev', () => {
    const deps = cargoDependencies([
      '[dependencies]',
      'a = { path = "../a" }',
      'b.path = "../b"',
      '[dependencies.c]',
      'path = "../c"',
      "[target.'cfg(unix)'.dependencies]",
      'd = { version = "1", path = "../d" }',
      '[workspace.dependencies.f]',
      'path = "crates/f"',
      '[dev-dependencies]',
      'e = { path = "../e" }',
    ].join('\n'));
    assert.deepEqual(deps.filter((d) => d.path).map((d) => [d.name, d.path]), [['a', '../a'], ['b', '../b'], ['c', '../c'], ['d', '../d'], ['f', 'crates/f']]);
  });
});

describe('router', () => {
  routerCases(() => base);
});
