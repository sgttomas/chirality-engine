// PR router cases for gate-scripts.test.mjs (AC-003, AC-004): each builds a
// commit pair in a scratch clone and reads the router's verdict and reasons.

import assert from 'node:assert/strict';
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
    const { result } = pair(b(), (d) => append(d, 'packages/ui/src/state/store.ts', '\nexport const routerCase = 1;\n'));
    assertOrdinary(result);
  });

  test('AC-003 ordinary: a new test added and a description-only scope edit', () => {
    const { result } = pair(b(), (d) => {
      write(d, TS_TEST, 'import { expect, test } from "vitest";\ntest("x", () => expect(1).toBe(1));\n');
      replaceOnce(d, SOW, 'It serves SOW-003', 'It serves, in order, SOW-003');
      replaceOnce(d, 'execution/PKG-01/DEL-01-02/deliverable.yaml', '    when: Before the steps that call them are added to harness.', '    when: Before any step that calls them is added to harness.');
    });
    assertOrdinary(result);
  });

  test('AC-003 (a) deleted test file', () => {
    const { result } = pair(b(), (d) => sh(d, ['rm', '-q', 'crates/embedded/tests/embedded_memory.rs']));
    assertReason(result, 'a', /^crates\/embedded\/tests\/embedded_memory\.rs: test or fixture deleted$/);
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
    const file = 'crates/engine/src/assignment/read_tests.rs';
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

  test('AC-003 (a) edit under .github/', () => {
    const { result } = pair(b(), (d) => append(d, '.github/workflows/checks.yml', '# case\n'));
    assertReason(result, 'a', /^\.github\/workflows\/checks\.yml: edit under \.github\/$/);
  });

  test('AC-003 (b) every named suppression marker', () => {
    const { result } = pair(b(), (d) => {
      write(d, 'crates/embedded/tests/router_case.rs', [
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
        'it.only("b", () => {});',
        'test.todo("c");',
      ].join('\n') + '\n');
    });
    const fired = result.reasons.filter((r) => r.trigger === 'b').map((r) => r.detail.replace(/ at line \d+$/, '').replace(/^adds /, ''));
    assert.deepEqual([...new Set(fired)].sort(), [
      '#![allow(...)]', '#[allow(...)]', '#[ignore]', '.only', '.skip', '.todo',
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

  test('AC-003 (e) HighConsequence: yes Module', () => {
    const { result } = pair(b(), (d) => append(d, 'crates/tauri/src/lib.rs', '\n// case\n'));
    assertReason(result, 'e', /^crates\/tauri\/src\/lib\.rs: home MOD-04 is HighConsequence: yes$/);
  });

  test('AC-003 (f) standing rules and docs', () => {
    const { result } = pair(b(), (d) => {
      append(d, 'SPEC.md', '\n');
      append(d, 'docs/embedding.md', '\n');
    });
    assertReason(result, 'f', /^SPEC\.md: /);
    assertReason(result, 'f', /^docs\/embedding\.md: /);
  });

  test('AC-004 the same pair gives byte-identical output, text and JSON', () => {
    const { dir, from, to } = pair(b(), (d) => {
      append(d, 'crates/tauri/src/lib.rs', '\n#[allow(dead_code)]\nfn x() {}\n');
      append(d, 'packages/ui/src/state/store.ts', '\n');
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

  test('router CLI rejects an unknown revision', () => {
    const r = runScript('pr-router.mjs', ['--base', 'no-such-rev', '--head', 'HEAD', '--root', b()]);
    assert.equal(r.status, 2);
  });
}
