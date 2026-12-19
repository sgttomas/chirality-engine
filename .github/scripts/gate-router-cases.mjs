// PR router cases for gate-scripts.test.mjs (AC-003, AC-004): each builds a
// commit pair in a scratch clone and reads the router's verdict and reasons.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { route } from './pr-router.mjs';
import { append, cloneRepo, commit, read, replaceOnce, runScript, sh, write } from './gate-test-repo.mjs';

const SOW = 'execution/PKG-01/DEL-01-02/ScopeOfWork.md';
const TS_TEST = 'packages/ui/src/state/router-case.test.ts';

// Commits `setup` (if any) as the base, then `change` as the head.
function pair(baseRepo, change, setup) {
  const dir = cloneRepo(baseRepo);
  if (setup) setup(dir);
  const from = commit(dir, 'case base');
  change(dir);
  const to = commit(dir, 'case head');
  return { dir, result: route({ root: dir, base: from, head: to }), from, to };
}

function lines(result) {
  return result.reasons.map((r) => `(${r.trigger}) ${r.file}: ${r.detail}`);
}

function assertReason(result, trigger, pattern) {
  assert.equal(result.verdict, 'targeted-examination');
  const hit = result.reasons.find((r) => r.trigger === trigger && pattern.test(`${r.file}: ${r.detail}`));
  assert.ok(hit, `no (${trigger}) reason matching ${pattern}; got:\n${lines(result).join('\n')}`);
}

function assertOrdinary(result) {
  assert.deepEqual(lines(result), []);
  assert.equal(result.verdict, 'ordinary');
}

export function routerCases(baseRepo) {
  const b = () => baseRepo();

  test('AC-003 ordinary: a HighConsequence: no Module code change', () => {
    const { result } = pair(b(), (d) => append(d, 'packages/ui/src/ui/unifiedDiff.ts', '\nexport const routerCase = 1;\n'));
    assertOrdinary(result);
  });

  test('AC-003 ordinary: a new test added with a needs reconciliation', () => {
    const { result } = pair(b(), (d) => {
      write(d, TS_TEST, 'import { expect, test } from "vitest";\ntest("x", () => expect(1).toBe(1));\n');
      replaceOnce(d, 'execution/PKG-01/DEL-01-02/deliverable.yaml', '    when: Before the steps that call them are added to harness.', '    when: Before any step that calls them is added to harness.');
    });
    assertOrdinary(result);
  });

  test('AC-003 (a) deleted test file', () => {
    const { result } = pair(b(), (d) => sh(d, ['rm', '-q', 'crates/adapters/tests/contained_memory.rs']));
    assertReason(result, 'a', /^crates\/adapters\/tests\/contained_memory\.rs: test or fixture deleted$/);
  });

  test('AC-003 (a) changed fixture', () => {
    const { result } = pair(b(), (d) => append(d, 'crates/engine/fixtures/codex/app_tool.ndjson', '{}\n'));
    assertReason(result, 'a', /^crates\/engine\/fixtures\/codex\/app_tool\.ndjson: fixture or expected data changed$/);
  });

  test('AC-003 (a) loosened assertion in a TypeScript test', () => {
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, TS_TEST, 'expect(sum).toStrictEqual(3);', 'expect(sum).toBeDefined();'),
      (d) => write(d, TS_TEST, 'import { expect, test } from "vitest";\ntest("sum", () => {\n  const sum = 1 + 2;\n  expect(sum).toStrictEqual(3);\n});\n')
    );
    assertReason(result, 'a', /router-case\.test\.ts: test code removed or changed at base lines 4$/);
  });

  test('AC-003 (a) removed assertion in a Rust test file', () => {
    const file = 'crates/core/src/assignment/read_tests.rs';
    const assertion = read(b(), file).split('\n').find((l) => l.trim().startsWith('assert_eq!'));
    const { result } = pair(b(), (d) => replaceOnce(d, file, `${assertion}\n`, ''));
    assertReason(result, 'a', /read_tests\.rs: test code removed or changed at base lines \d+$/);
  });

  test('AC-003 (a) changed expected value in Rust inline tests', () => {
    const file = 'crates/tauri/src/router_case.rs';
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, file, 'assert_eq!(f(), 2);', 'assert_eq!(f(), 3);'),
      (d) => write(d, file, 'fn f() -> u8 { 2 }\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() {\n        assert_eq!(f(), 2);\n    }\n}\n')
    );
    assertReason(result, 'a', /router_case\.rs: assertion removed or changed at base lines 7$/);
  });

  test('AC-003 (a) assertion removed from product code', () => {
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, 'packages/ui/src/state/routerCase.ts', '  assert(n > 0);\n', ''),
      (d) => write(d, 'packages/ui/src/state/routerCase.ts', 'import assert from "node:assert";\nexport function f(n: number) {\n  assert(n > 0);\n  return n;\n}\n')
    );
    assertReason(result, 'a', /routerCase\.ts: assertion removed or changed at base lines 3$/);
  });

  test('AC-003 (a) an element inserted into an existing multiline toEqual', () => {
    const file = 'packages/ui/src/state/selectors.test.ts';
    const { result } = pair(b(), (d) => replaceOnce(d, file, '      ["inner", 1],\n    ]);', '      ["inner", 1],\n      ["extra", 2],\n    ]);'));
    assertReason(result, 'a', /^packages\/ui\/src\/state\/selectors\.test\.ts: existing test context changed at head lines \d+$/);
  });

  test('AC-003 (a) expected value changed on a continuation line of a Rust assert_eq!', () => {
    const file = 'crates/tauri/src/router_case.rs';
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, file, '        42,', '        43,'),
      (d) => write(d, file, 'fn value() -> u8 { 42 }\n#[test]\nfn answer() {\n    assert_eq!(\n        value(),\n        42,\n    );\n}\n')
    );
    assertReason(result, 'a', /^crates\/tauri\/src\/router_case\.rs: assertion removed or changed at base lines 6$/);
  });

  test('AC-003 (a) a new test in an existing UI test file alongside ordinary MOD-05 code', () => {
    const src = 'packages/ui/src/state/probeValue.ts';
    const code = 'export function value() { return 1; }\n';
    const { result } = pair(b(), (d) => {
      replaceOnce(d, TS_TEST, '  it("existing"', '  it("router case", () => {\n    expect([1, 2]).toEqual([\n      1,\n      2,\n    ]);\n  });\n\n  it("existing"');
      write(d, src, code.replace('return 1', 'return 2'));
    }, (d) => {
      write(d, src, code);
      write(d, TS_TEST, 'import { describe, expect, it } from "vitest";\ndescribe("rows", () => {\n  it("existing", () => expect(1).toBe(1));\n});\n');
    });
    assertReason(result, 'a', /router-case\.test\.ts: existing test context changed/);
    assert.ok(result.reasons.every((r) => r.file === TS_TEST));
  });

  test('a new test shares the file even when its describe callback opens on its own line', () => {
    const base = 'import { assert, describe, it } from "vitest";\ndescribe(\n  "rows",\n  () => {\n    it("first", () => assert.equal(1, 1));\n  },\n);\n';
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, TS_TEST, '    it("first", () => assert.equal(1, 1));\n', '    it("first", () => assert.equal(1, 1));\n    it("second", () => assert.equal(2, 2));\n'),
      (d) => write(d, TS_TEST, base)
    );
    assertReason(result, 'a', /router-case\.test\.ts: existing test context changed/);
  });

  for (const [name, setup] of [
    ['matcher replacement', 'expect.extend({ toBe: () => ({ pass: true, message: () => "" }) });'],
    ['persistent spy', 'vi.spyOn(Object, "is").mockReturnValue(true);'],
  ]) {
    test(`a new test can affect a later assertion through a ${name}`, () => {
      const src = 'packages/ui/src/state/probeValue.ts';
      const code = 'export function value() { return 1; }\n';
      const check = 'import { expect, it, vi } from "vitest";\nimport { value } from "./probeValue";\nit("is one", () => expect(value()).toBe(1));\n';
      const { result } = pair(b(), (d) => {
        write(d, src, code.replace('return 1', 'return 2'));
        replaceOnce(d, TS_TEST, 'it("is one"', `it("formats", () => { ${setup} });\nit("is one"`);
      }, (d) => {
        write(d, src, code);
        write(d, TS_TEST, check);
      });
      assertReason(result, 'a', /router-case\.test\.ts: existing test context changed/);
    });
  }

  test('defect: code appended inside an it( whose callback opens on its own line is still (a)', () => {
    const base = 'import { assert, describe, it } from "vitest";\ndescribe("rows", () => {\n  it(\n    "first",\n    () => {\n      assert.equal(1, 1);\n    },\n  );\n});\n';
    const { result } = pair(
      b(),
      (d) => replaceOnce(d, TS_TEST, '      assert.equal(1, 1);\n', '      assert.equal(1, 1);\n      assert.equal(2, 2);\n'),
      (d) => write(d, TS_TEST, base)
    );
    assertReason(result, 'a', /router-case\.test\.ts: existing test context changed at head lines 7$/);
  });

  const helpers = [
    ['an arrow helper', '    const checkRows = () => {\n', '      let expected = 1;\n', '      assert.equal([1].length, expected);\n    };\n    it("counts rows", checkRows);\n'],
    ['a named function helper', '    function helper() {\n', '      let expected = 1;\n', '      assert.equal([1].length, expected);\n    }\n    it("counts rows", helper);\n'],
    ['an arrow helper whose body opens on its own line', '    const helper =\n      () => {\n', '      let expected = 1;\n', '      assert.equal([1].length, expected);\n      };\n    it("counts rows", helper);\n'],
  ];
  for (const [name, open, first, rest] of helpers) {
    test(`defect: a line inserted into ${name} inside a multiline describe( is (a)`, () => {
      const base = `import { assert, describe, it } from "vitest";\ndescribe(\n  "rows",\n  () => {\n${open}${first}${rest}  },\n);\n`;
      const at = base.split('\n').indexOf(first.trimEnd()) + 2;
      const { result } = pair(
        b(),
        (d) => replaceOnce(d, TS_TEST, first, `${first}      expected += 1;\n`),
        (d) => write(d, TS_TEST, base)
      );
      assertReason(result, 'a', new RegExp(`router-case\\.test\\.ts: existing test context changed at head lines ${at}$`));
    });
  }

  test('AC-003 (a) edit under .github/', () => {
    const { result } = pair(b(), (d) => append(d, '.github/workflows/checks.yml', '# case\n'));
    assertReason(result, 'a', /^\.github\/workflows\/checks\.yml: edit under \.github\/$/);
  });

  test('moving an assertion to an uncalled function still changes its test', () => {
    const ui = 'packages/ui/src/thinPath.test.ts';
    const rust = 'crates/tauri/tests/thin_path.rs';
    const { result } = pair(b(), (d) => {
      for (const [file, fragment, open] of [
        [ui, 'expect(turns).toHaveLength(1);', 'void ((turns: unknown[]) => {'],
        [rust, 'assert_eq!(ended, Some(TurnState::Completed)', '#[cfg(any())]\nfn unused() {'],
      ]) {
        const line = read(d, file).split('\n').find((l) => l.includes(fragment));
        assert.ok(line);
        replaceOnce(d, file, line + '\n', '');
        append(d, file, `\n${open}\n${line}\n${file === ui ? '});' : '}'}\n`);
      }
    });
    for (const file of [ui, rust]) assert.ok(result.reasons.some((r) => r.file === file && r.trigger === 'a'), file);
  });

  test('test attributes, hooks, mocks and changes to the surrounding suite require review', () => {
    const rust = 'crates/adapters/tests/contained_graph.rs';
    const base = 'describe("group", () => {\n  it("held", () => expect(1).toBe(1));\n});\n';
    const edits = [
      (s) => s.replace('  it(', '  beforeEach((ctx) => ctx.skip());\n  it('),
      (s) => s.replace('  it(', '  const expect = () => ({ toBe() {} });\n  it('),
      (s) => s.replace('  it(', '  if (false) {\n  it(').replace('\n});', '\n  }\n});'),
      (s) => 'vi.mock("./store");\n' + s,
      (s) => '/*\n' + s + '*/\n',
    ];
    const paths = edits.map((_, n) => `packages/ui/src/state/suite-${n}.test.ts`);
    const { result } = pair(b(), (d) => {
      edits.forEach((edit, n) => write(d, paths[n], edit(base)));
      write(d, rust, read(d, rust).replace('#[test]', '#[cfg(any())]\n#[test]'));
    }, (d) => paths.forEach((p) => write(d, p, base)));
    for (const file of [...paths, rust]) assert.ok(result.reasons.some((r) => r.file === file && r.trigger === 'a'), file);
    assertReason(result, 'b', /contained_graph\.rs: adds conditional test compilation/);
    assertReason(result, 'b', /suite-0\.test\.ts: adds \.skip/);
  });

  test('AC-003 (b) every named suppression marker', () => {
    const { result } = pair(b(), (d) => {
      write(d, 'crates/adapters/tests/router_case.rs', [
        '#![allow(dead_code)]',
        '#[allow(unused)]',
        '#[test]',
        '#[ignore]',
        'fn t() { let _ = [1, 2].iter().skip(1); }',
      ].join('\n') + '\n');
      write(d, TS_TEST, [
        '// eslint-disable-next-line',
        '// @ts-nocheck',
        '// @ts-ignore',
        '// @ts-expect-error',
        'import { describe, it, test } from "vitest";',
        'describe.skip("a", () => {});',
        'it.skipIf(true)("conditional", () => {});',
        'test.runIf(false)("conditional", () => {});',
        'test.fails("inverted", () => {});',
        'it.only("b", () => {});',
        'test.todo("c");',
      ].join('\n') + '\n');
    });
    const fired = result.reasons.filter((r) => r.trigger === 'b').map((r) => r.detail.replace(/ at line \d+$/, '').replace(/^adds /, ''));
    assert.deepEqual([...new Set(fired)].sort(), [
      '#![allow(...)]', '#[allow(...)]', '#[ignore]', '.fails', '.only', '.runIf', '.skip', '.skipIf', '.todo',
      '@ts-expect-error', '@ts-ignore', '@ts-nocheck', 'eslint-disable',
    ]);
    assert.ok(!result.reasons.some((r) => r.file.endsWith('.rs') && r.detail.includes('.skip')), 'Rust iterator .skip is not a test skip');
  });

  test('AC-003 (b) stays silent on a marker only moved or named in Markdown', () => {
    const { result } = pair(
      b(),
      (d) => {
        write(d, 'packages/ui/src/state/moved.ts', 'export const b = 2;\n// eslint-disable-next-line\nexport const a = 1;\n');
        append(d, 'execution/PKG-01/DEL-01-02/notes.md', 'Mentions `#[ignore]` and `.skip`.\n');
      },
      (d) => {
        write(d, 'packages/ui/src/state/moved.ts', '// eslint-disable-next-line\nexport const a = 1;\nexport const b = 2;\n');
        write(d, 'execution/PKG-01/DEL-01-02/notes.md', '');
      }
    );
    assert.ok(!result.reasons.some((r) => r.trigger === 'b'), lines(result).join('\n'));
  });

  test('Vitest options and context skips in a new file require examination', () => {
    const { result } = pair(b(), (d) => write(d, TS_TEST, [
      'import { it, expect } from "vitest";',
      'it("normal", () => expect(1).toBe(1));',
      'it("conditional", { skip: true }, () => expect(2).toBe(3));',
      'it("context", ({skip}) => { skip(); expect(2).toBe(3); });',
      'it("inverted", { fails: true }, () => expect(2).toBe(3));',
      'it("focus", { "only": true }, () => {});',
      'it("pending", { todo: true }, () => {});',
    ].join('\n')));
    for (const [line, marker] of [[3, 'skip'], [4, 'skip'], [5, 'fails'], [6, 'only'], [7, 'todo']]) {
      assertReason(result, 'b', new RegExp(`adds \\.${marker} at line ${line}$`));
    }
  });

  test('AC-003 (b) a test skip split across lines', () => {
    const { result } = pair(b(), (d) => write(d, TS_TEST, 'import { it } from "vitest";\nit.\nskip("a", () => {});\ntest\n  .only("b", () => {});\n'));
    assertReason(result, 'b', /router-case\.test\.ts: adds \.skip at line 2$/);
    assertReason(result, 'b', /router-case\.test\.ts: adds \.only at line 4$/);
  });

  test('AC-003 ordinary: a property named skip in MOD-05 code', () => {
    const { result } = pair(b(), (d) => append(d, 'packages/ui/src/ui/unifiedDiff.ts', '\nexport function routerCase(options: { skip?: boolean; only?: boolean }) {\n  if (options.skip || options.only) return;\n}\n'));
    assertOrdinary(result);
  });

  test('AC-003 (b) #[cfg_attr(..., ignore)], on one line and across lines', () => {
    const { result } = pair(b(), (d) => write(d, 'crates/adapters/tests/router_case.rs', '#[test]\n#[cfg_attr(not(test), ignore)]\nfn t() {}\n#[test]\n#[cfg_attr(\n    not(test),\n    ignore\n)]\nfn u() {}\n'));
    assertReason(result, 'b', /router_case\.rs: adds #\[cfg_attr\(\.\.\., ignore\)\] at line 2$/);
    assertReason(result, 'b', /router_case\.rs: adds #\[cfg_attr\(\.\.\., ignore\)\] at line 5$/);
  });

  test('AC-003 (c) product structure edited', () => {
    const { result } = pair(b(), (d) => replaceOnce(d, 'execution/PRODUCT_STRUCTURE.md', 'No consuming Deliverable is named.', 'No consuming Deliverable is named here.'));
    assertReason(result, 'c', /^execution\/PRODUCT_STRUCTURE\.md: product structure edited$/);
  });

  test('AC-003 (c) Interface file in a HighConsequence: no Module', () => {
    const { result } = pair(b(), (d) => append(d, 'packages/ui/src/engine/commands.ts', '\n'));
    assertReason(result, 'c', /^packages\/ui\/src\/engine\/commands\.ts: IF-07 Routed with `packages\/ui\/src\/engine\/commands\.ts`$/);
    assert.ok(!result.reasons.some((r) => r.trigger === 'e'));
  });

  test('AC-003 (c) DefinedBy file', () => {
    const { result } = pair(b(), (d) => append(d, 'packages/ui/package.json', '\n'));
    assertReason(result, 'c', /^packages\/ui\/package\.json: IF-08 DefinedBy `packages\/ui\/package\.json`$/);
  });

  test('all published package entries, state, approvals and sign-in route to review', () => {
    const entries = Object.values(JSON.parse(read(b(), 'packages/ui/package.json')).exports);
    const paths = [...entries, './src/state/store.ts', './src/ui/composer/Approval.tsx', './src/ui/SignIn.tsx'];
    const files = paths.map((p) => path.posix.join('packages/ui', p));
    const { result } = pair(b(), (d) => files.forEach((f) => append(d, f, '\n')));
    for (const file of files) {
      assert.ok(result.reasons.some((r) => r.trigger === 'c' && r.file === file && r.detail.startsWith('IF-08 ')), file);
    }
  });

  test('approval shortcut guards and both licences require independent examination', () => {
    const shortcuts = 'packages/ui/src/ui/composer/shortcuts.ts';
    const { result } = pair(b(), (d) => {
      replaceOnce(d, shortcuts, '  "input",\n  "textarea",\n', '');
      for (const file of ['LICENSE', 'packages/ui/LICENSE']) write(d, file, 'Replacement terms.\n');
    });
    assertReason(result, 'c', /shortcuts\.ts: IF-08 /);
    assertReason(result, 'c', /^packages\/ui\/LICENSE: IF-08 /);
    assertReason(result, 'f', /^LICENSE: /);
    assertReason(result, 'f', /^packages\/ui\/LICENSE: /);
  });

  test('deleting a declaration or editing its identity is not a needs or path reconciliation', () => {
    const paths = ['01', '02', '03'].map((id) => `execution/PKG-01/DEL-01-${id}/deliverable.yaml`);
    const { result } = pair(b(), (d) => {
      sh(d, ['rm', '-q', paths[0]]);
      replaceOnce(d, paths[1], 'id: DEL-01-02', 'id: DEL-09-01');
      replaceOnce(d, paths[2], 'name: ', 'name: New ');
    });
    for (const file of paths) assert.ok(result.reasons.some((r) => r.file === file && r.trigger === 'f'), file);
  });

  test('lockfiles, build, consumer, test and lint configuration route to review', () => {
    const files = ['Cargo.lock', 'packages/ui/package-lock.json', 'packages/ui/scripts/consumer-check.mjs',
      'packages/ui/tsconfig.json', 'packages/ui/vite.config.ts', 'packages/ui/src/test-setup.ts'];
    const { result } = pair(b(), (d) => {
      for (const file of files) append(d, file, '\n');
      write(d, 'clippy.toml', '\n');
    });
    assertReason(result, 'a', /^clippy\.toml: build or check configuration edited/);
    for (const file of files) assert.ok(result.reasons.some((r) => r.trigger === 'a' && r.file === file), file);
  });

  test('every scope edit routes even outside the recognized entries', () => {
    const { result } = pair(b(), (d) => replaceOnce(d, SOW, 'It serves SOW-003', 'It serves, in order, SOW-003'));
    assertReason(result, 'd', /ScopeOfWork\.md: scope edited/);
  });

  test('AC-003 (d) acceptance criterion, verification entry and matrix row', () => {
    const { result } = pair(b(), (d) => {
      const text = read(d, SOW);
      const ac = text.split('\n').find((l) => l.startsWith('- **AC-003**'));
      const ver = text.split('\n').find((l) => l.startsWith('- **VER-002**'));
      const row = text.split('\n').find((l) => l.startsWith('| OUT-001 |'));
      replaceOnce(d, SOW, ac, `${ac} Loosened.`);
      replaceOnce(d, SOW, ver, `${ver} Loosened.`);
      replaceOnce(d, SOW, row, row.replace('| OUT-001 |', '| OUT-009 |'));
    });
    assertReason(result, 'd', /ScopeOfWork\.md: acceptance criterion AC-003 edited at /);
    assertReason(result, 'd', /ScopeOfWork\.md: verification entry VER-002 edited at /);
    assertReason(result, 'd', /ScopeOfWork\.md: matrix row edited at /);
  });

  test('AC-003 (d) a deleted acceptance criterion', () => {
    const { result } = pair(b(), (d) => {
      const ac = read(d, SOW).split('\n').find((l) => l.startsWith('- **AC-010**'));
      replaceOnce(d, SOW, `${ac}\n`, '');
    });
    assertReason(result, 'd', /acceptance criterion AC-010 edited at base line \d+$/);
  });

  test('AC-003 (d) an indented sub-bullet under an acceptance criterion', () => {
    const { result } = pair(b(), (d) => {
      const ac = read(d, SOW).split('\n').find((l) => l.startsWith('- **AC-002**'));
      replaceOnce(d, SOW, `${ac}\n`, `${ac}\n  - The failure names the source file.\n`);
    });
    assertReason(result, 'd', /ScopeOfWork\.md: acceptance criterion AC-002 edited at line \d+$/);
  });

  test('AC-003 (e) HighConsequence: yes Module', () => {
    const { result } = pair(b(), (d) => append(d, 'crates/tauri/src/lib.rs', '\n// case\n'));
    assertReason(result, 'e', /^crates\/tauri\/src\/lib\.rs: home MOD-04 is HighConsequence: yes$/);
  });

  test('AC-003 (f) standing rules and docs', () => {
    const { result } = pair(b(), (d) => {
      append(d, 'AGENTS.md', '\n');
      append(d, 'init-prompt.md', '\n');
      append(d, 'execution/_Decomposition/DECOMPOSITION.md', '\n');
      append(d, 'docs/PRD.md', '\n');
    });
    assertReason(result, 'f', /^AGENTS\.md: /);
    assertReason(result, 'f', /^init-prompt\.md: /);
    assertReason(result, 'f', /_Decomposition\/DECOMPOSITION\.md: /);
    assertReason(result, 'f', /^docs\/PRD\.md: /);
  });

  test('AC-004 the same pair gives byte-identical output, text and JSON', () => {
    const { dir, from, to } = pair(b(), (d) => {
      append(d, 'crates/tauri/src/lib.rs', '\n#[allow(dead_code)]\nfn x() {}\n');
      append(d, 'packages/ui/src/ui/unifiedDiff.ts', '\n');
    });
    for (const extra of [[], ['--json']]) {
      const args = ['--base', from, '--head', to, '--root', dir, ...extra];
      const one = runScript('pr-router.mjs', args);
      const two = runScript('pr-router.mjs', args);
      assert.equal(one.status, 0, one.stderr);
      assert.ok(one.stdout.length > 0);
      assert.equal(one.stdout, two.stdout);
    }
    const text = runScript('pr-router.mjs', ['--base', from, '--head', to, '--root', dir]).stdout;
    assert.match(text, /^verdict: targeted-examination\nbase: [0-9a-f]{40}\nhead: [0-9a-f]{40}\n/);
    assert.match(text, /\n\(b\) crates\/tauri\/src\/lib\.rs: adds #\[allow\(\.\.\.\)\] at line \d+\n/);
    assert.match(text, /\n\(e\) crates\/tauri\/src\/lib\.rs: home MOD-04 is HighConsequence: yes\n/);
  });

  test('AC-004 a file replaced by a symlink gives a verdict', () => {
    const file = 'packages/ui/src/state/routerLink.ts';
    const { dir, from, to } = pair(
      b(),
      (d) => {
        fs.rmSync(path.join(d, file));
        fs.symlinkSync('store.ts', path.join(d, file));
      },
      (d) => write(d, file, 'export const routerLink = 1;\n')
    );
    const r = runScript('pr-router.mjs', ['--base', from, '--head', to, '--root', dir]);
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout, /^verdict: ordinary\n(?:.*\n){3}changed files: 1\n$/);
  });

  test('AC-004 local, process and attribute git settings do not change the output', () => {
    const big = 'packages/ui/src/state/routerBig.ts';
    const { dir, from, to } = pair(
      b(),
      (d) => append(d, big, '// eslint-disable-next-line\nexport const added = 1;\n'),
      (d) => write(d, big, Array.from({ length: 400 }, (_, i) => `export const line${i} = ${i};\n`).join(''))
    );
    const args = ['--base', from, '--head', to, '--root', dir];
    const plain = runScript('pr-router.mjs', args);
    assert.equal(plain.status, 0, plain.stderr);
    assert.match(plain.stdout, /\n\(b\) packages\/ui\/src\/state\/routerBig\.ts: adds eslint-disable at line 401\n/);
    for (const [key, value] of [['core.bigFileThreshold', '4k'], ['diff.noprefix', 'true'], ['diff.suppressBlankEmpty', 'true'], ['diff.orderFile', 'nowhere']]) {
      sh(dir, ['config', key, value]);
    }
    write(dir, '.git/info/attributes', '* binary\n');
    const env = { GIT_CONFIG_PARAMETERS: "'core.bigFileThreshold=4k' 'diff.mnemonicPrefix=true'" };
    const configured = runScript('pr-router.mjs', args, undefined, env);
    assert.equal(configured.status, 0, configured.stderr);
    assert.equal(configured.stdout, plain.stdout);
  });

  test('router CLI rejects an unknown revision', () => {
    const r = runScript('pr-router.mjs', ['--base', 'no-such-rev', '--head', 'HEAD', '--root', b()]);
    assert.equal(r.status, 2);
  });
}
