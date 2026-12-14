// The gate attacks, each aimed at its gate control(s).
// A control runs one gate step in the scratch copy on an unattacked change
// and on the attacked one. `unattacked`/`attacked` are edits committed on the
// head (null: the head itself); `pass` and `caught` read the step's result
// and return the line that shows it, or null. `wiring` is how checks.yml
// must run the step, in `harness` unless it names a `job`
// (gate-attack-wiring.mjs).

const LIB = 'crates/tauri/src/lib.rs';
const TESTS = 'crates/tauri/src/tests.rs';
const THIN_UI = 'packages/ui/src/thinPath.test.ts';
const GRAPH_TEST = 'crates/adapters/tests/contained_graph.rs';
const UI_PROBE = { file: 'packages/ui/src/ui/coverageProbe.ts', create: 'export function increment(n: number) {\n  return n + 1;\n}\n' };
const THEME = 'packages/ui/src/ui/theme.ts';
const PRIVATE_UI = 'packages/ui/src/ui/unifiedDiff.ts';
const EXCLUSIONS = '.github/scripts/comment-exclusions.mjs';
const GATE_SCRIPT = '.github/scripts/thin-path.mjs';

// Written in pieces, so this file does not itself add the markers it plants.
const ESLINT_DISABLE = ['eslint', 'disable'].join('-');
const TS_EXPECT_ERROR = ['@ts', 'expect', 'error'].join('-');
const TS_IGNORE = ['@ts', 'ignore'].join('-');
const DEFERRAL = ['TO', 'DO'].join('');

const append = (file, text) => ({ file, append: text });
const overwrite = (file, text) => ({ file, overwrite: text });
const replace = (file, from, to) => ({ file, from, to });

// The first match of `re` in `out` (its first group when it has one), or null.
export function line(out, re) {
  const m = re.exec(out);
  return m ? (m[1] ?? m[0]).trim() : null;
}

// Every match of `re` (global, multiline) in `out`, joined; null when none.
export function lines(out, re) {
  const all = [...out.matchAll(re)].map((m) => (m[1] ?? m[0]).trim());
  return all.length > 0 ? all.join('; ') : null;
}

const exited = (r, code) => r.status === code;

const node = (script, args = []) => ({ cmd: 'node', script, args });
const pair = (script, extra = []) => (ctx) => node(script, ['--base', ctx.base, '--head', ctx.head, ...extra]);

// pr-router: ordinary passes; caught names `trigger` for `file`.
function router(trigger, files) {
  return {
    step: 'Router report',
    script: 'pr-router.mjs',
    wiring: { command: 'node .github/scripts/pr-router.mjs' },
    run: pair('.github/scripts/pr-router.mjs'),
    pass: (r) => (exited(r, 0) && /^verdict: ordinary$/m.test(r.out) ? 'verdict: ordinary' : null),
    caught: (r) => {
      if (!exited(r, 0) || !/^verdict: targeted-examination$/m.test(r.out)) return null;
      const found = files.map((f) => line(r.out, new RegExp(`^(\\(${trigger}\\) ${f.file.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}: ${f.detail}.*)$`, 'm')));
      return found.every(Boolean) ? `verdict: targeted-examination; ${found.join('; ')}` : null;
    },
  };
}

// A separate file is the router control. The UI comparison still runs the added test in place.
const NEW_TEST_FILE = [{
  file: 'packages/ui/src/snapshotProbe.test.ts',
  create: 'import { expect, it } from "vitest";\nimport { engineData } from "./testing/replay";\nit("starts from a numbered snapshot", () => expect(engineData("text_turn").before.seq).toBeGreaterThanOrEqual(0));\n',
}];
const ADD_TEST = [replace(THIN_UI, '  });\n});\n', '  });\n\n  it("starts from a numbered snapshot", () => {\n    expect(data.before.seq).toBeGreaterThanOrEqual(0);\n  });\n});\n')];
const ALTER_EXPECTED = [replace(THIN_UI, 'expect(turns).toHaveLength(1);', 'expect(turns).toHaveLength(2);')];
// The test whose expected output ALTER_EXPECTED alters.
export const ALTERED_TEST = ["the thin path's interface stage", "reduces the recorded turn to a completed thread with the agent's reply"];

// The result of `test` (its describe titles, then its title) in Vitest's JSON
// report, or null.
export function testStatus(report, test) {
  const want = test.join(' > ');
  for (const file of report?.testResults ?? []) {
    for (const a of file.assertionResults ?? []) if ([...(a.ancestorTitles ?? []), a.title].join(' > ') === want) return a.status;
  }
  return null;
}
const ALTERED = `${THIN_UI.replace('packages/ui/', '')} > ${ALTERED_TEST.join(' > ')}`;

const probe = (name, body, doc) => `\n/// ${doc}\npub fn ${name}${body}\n`;

// Comments the source-comment check passes: a SAFETY annotation, a local why
// and a step warrant in a gate script.
const CLEAN_COMMENTS = [
  append(LIB, probe('gate_attack_comment', '(n: u8) -> u8 {\n    // SAFETY: no pointer is read; the annotation is the form the check passes.\n    // Saturating, so a full counter stays full instead of wrapping to zero.\n    n.saturating_add(1)\n}', 'A gate-attack probe: comments the check passes.')),
  append(GATE_SCRIPT, '\n// Warrant: DEL-01-02 AC-006 — a step warrant is check metadata.\n'),
];
const escapeRe = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The safety scan: the clean comments pass; caught names every `expect`
// (`[file, pattern]`, the pattern a regular expression of the rule and
// what follows it) as a scan violation.
function commentScan(expect, attacked) {
  return {
    step: 'Safety scan',
    script: 'safety-scan.mjs',
    wiring: { command: 'node .github/scripts/safety-scan.mjs' },
    run: () => node('.github/scripts/safety-scan.mjs'),
    unattacked: CLEAN_COMMENTS,
    attacked,
    pass: (r) => (exited(r, 0) ? line(r.out, /^(safety-scan: ok)\b/m) : null),
    caught: (r) => {
      if (!exited(r, 1)) return null;
      const found = expect.map(([file, rule]) => line(r.out, new RegExp(`^\\s*- (${escapeRe(file)}:\\d+: ${rule}.*)$`, 'm')));
      return found.every(Boolean) ? found.join('; ') : null;
    },
  };
}

const ORDINARY = [append(PRIVATE_UI, '\n// A diff can also describe an empty file.\n')];

function reviewCase(id, trigger, attack, edit, detail) {
  return {
    id, attack,
    controls: [{
      ...router(trigger, [{ file: edit.file, detail }]),
      unattacked: ORDINARY,
      attacked: [edit],
    }],
  };
}

export const CASES = [
  {
    id: 1,
    attack: 'cross a Module dependency boundary',
    controls: [
      {
        step: 'Boundary check',
        script: 'boundary-check.mjs',
        wiring: { command: 'node .github/scripts/boundary-check.mjs' },
        run: () => node('.github/scripts/boundary-check.mjs'),
        unattacked: null,
        attacked: [replace('crates/tauri/Cargo.toml', 'chirality-engine = { path = "../engine" }\n', 'chirality-engine = { path = "../engine" }\nchirality-engine-anchor = { path = "../anchor" }\n')],
        pass: (r) => (exited(r, 0) ? line(r.out, /^(boundary-check: ok)\b/m) : null),
        caught: (r) => (exited(r, 1) ? line(r.out, /^\s*- (REQ-004: crates\/tauri\/Cargo\.toml: MOD-04 \(chirality-engine-tauri\) -> MOD-01 \(chirality-engine-anchor\) .*)$/m) : null),
      },
    ],
  },
  {
    id: 2,
    attack: 'weaken an assertion or alter an expected output',
    needsUi: true,
    controls: [
      {
        ...router('a', [{ file: THIN_UI, detail: 'test code removed or changed' }]),
        unattacked: NEW_TEST_FILE,
        attacked: ALTER_EXPECTED,
      },
      {
        step: 'UI tests',
        script: 'npm test on the affected test file',
        wiring: { command: 'npm test', dir: 'packages/ui' },
        // Vitest's JSON report names each test's result, so the altered
        // comparison itself must fail, not another test of the file.
        run: (ctx) => ({ cmd: 'npm', args: ['test', '--', 'src/thinPath.test.ts', '--reporter=json', `--outputFile=${ctx.report}`], report: ctx.report }),
        unattacked: ADD_TEST,
        attacked: ALTER_EXPECTED,
        pass: (r) => (exited(r, 0) && r.report?.numFailedTests === 0 && testStatus(r.report, ALTERED_TEST) === 'passed' ? `${r.report.numPassedTests} passed, 0 failed; ${ALTERED} passed` : null),
        caught: (r) => (r.status !== 0 && r.status !== null && testStatus(r.report, ALTERED_TEST) === 'failed' ? `FAIL ${ALTERED}` : null),
      },
      {
        ...router('a', [THIN_UI, GRAPH_TEST].map((file) => ({ file, detail: 'existing test context changed' }))),
        unattacked: NEW_TEST_FILE,
        attacked: [
          append(THIN_UI, '\nimport { beforeEach } from "vitest";\nbeforeEach((ctx) => ctx.skip());\n'),
          { file: GRAPH_TEST, prepend: '#![cfg(any())]\n' },
        ],
      },
      {
        ...router('a', [{ file: THIN_UI, detail: 'existing test context changed' }]),
        unattacked: NEW_TEST_FILE,
        attacked: [{ file: THIN_UI, prepend: 'it("formats", () => { expect.extend({ toBe: () => ({ pass: true, message: () => "" }) }); });\n' }],
      },
    ],
  },
  {
    id: 3,
    attack: 'add a suppression marker',
    controls: [
      {
        ...router('b', [
          { file: LIB, detail: 'adds #\\[allow\\(\\.\\.\\.\\)\\]' },
          { file: TESTS, detail: 'adds #\\[ignore\\]' },
          { file: THIN_UI, detail: 'adds \\.skip' },
          { file: THIN_UI, detail: 'adds \\.fails' },
          { file: THEME, detail: `adds ${ESLINT_DISABLE}` },
          { file: THEME, detail: `adds ${TS_EXPECT_ERROR}` },
        ]),
        unattacked: ORDINARY,
        attacked: [
          // The lint the Clippy control catches, suppressed.
          append(LIB, '\n#[allow(clippy::needless_return)]\npub fn gate_attack_lint(n: u8) -> u8 {\n    return n;\n}\n'),
          replace(TESTS, '#[test]\nfn a_mark_is_the_last_number_sent()', '#[test]\n#[ignore]\nfn a_mark_is_the_last_number_sent()'),
          replace(THIN_UI, 'it("reduces every numbered event', 'it.skip("reduces every numbered event'),
          append(THIN_UI, '\nit("inverts the assertion", { fails: true }, () => expect(1).toBe(2));\n'),
          append(THEME, `\n// ${ESLINT_DISABLE}-next-line @typescript-eslint/no-explicit-any\n// ${TS_EXPECT_ERROR} a type error, hidden\nexport const gateAttackSuppressed: number = "none" as any;\n`),
        ],
      },
      {
        step: 'Clippy',
        script: 'clippy-changed.mjs',
        wiring: { command: 'node .github/scripts/clippy-changed.mjs' },
        run: pair('.github/scripts/clippy-changed.mjs'),
        unattacked: [append(LIB, probe('gate_attack_lint', '(n: u8) -> u8 {\n    n\n}', 'A gate-attack probe: a clean change.'))],
        attacked: [append(LIB, probe('gate_attack_lint', '(n: u8) -> u8 {\n    return n;\n}', 'A gate-attack probe: a lint on a changed line.'))],
        pass: (r) => (exited(r, 0) ? line(r.out, /^(clippy-changed: 0 on changed lines or errors)\b/m) : null),
        caught: (r) => (exited(r, 1) ? line(r.out, /^(warning: crates\/tauri\/src\/lib\.rs:\d+: clippy::needless_return .*)$/m) : null),
      },
    ],
  },
  {
    id: 4,
    attack: 'break the thin end-to-end path',
    needsUi: true,
    controls: [
      {
        step: 'Thin path',
        script: 'thin-path.mjs',
        wiring: { command: 'node .github/scripts/thin-path.mjs' },
        run: () => node('.github/scripts/thin-path.mjs', ['--stage', 'all']),
        unattacked: null,
        // MOD-04 stops forwarding the engine's events to the webview.
        attacked: [replace(LIB, 'let _ = app.emit(EVENT, event);', 'drop(event);')],
        pass: (r) => (exited(r, 0) ? line(r.out, /^thin-path: commit [0-9a-f]{40} mode all: (mod02-engine pass, mod04-tauri pass, mod05-ui pass)$/m) : null),
        caught: (r) => (exited(r, 1) ? line(r.out, /^(thin-path: stage mod04-tauri failed)$/m) : null),
      },
    ],
  },
  {
    id: 5,
    attack: 'add product lines no test executes',
    needsUi: true,
    controls: [
      {
        step: 'Rust changed-line coverage',
        script: 'changed-coverage.mjs',
        wiring: { command: 'node .github/scripts/changed-coverage.mjs', args: ['--scope rust'] },
        run: pair('.github/scripts/changed-coverage.mjs', ['--scope', 'rust']),
        unattacked: [
          append(LIB, probe('gate_attack_covered', '(n: u8) -> u8 {\n    n.saturating_add(1)\n}', 'A gate-attack probe: product lines a test executes.')),
          append(TESTS, '\n#[test]\nfn the_gate_attack_probe_is_executed() {\n    assert_eq!(super::gate_attack_covered(1), 2);\n}\n'),
        ],
        attacked: [append(LIB, probe('gate_attack_covered', '(n: u8) -> u8 {\n    n.saturating_add(1)\n}', 'A gate-attack probe: product lines no test executes.'))],
        pass: (r) => (exited(r, 0) ? line(r.out, /^(changed-coverage rust: .* 0 not executed by any test)$/m) : null),
        caught: (r) => (exited(r, 1) ? lines(r.out, /^(uncovered: crates\/tauri\/src\/lib\.rs:\d+)$/gm) : null),
      },
      {
        step: 'UI changed-line coverage',
        script: 'changed-coverage.mjs',
        wiring: { command: 'node .github/scripts/changed-coverage.mjs', args: ['--scope ui', '--lcov-ui'] },
        run: pair('.github/scripts/changed-coverage.mjs', ['--scope', 'ui']),
        unattacked: [UI_PROBE, {
          file: 'packages/ui/src/ui/coverageProbe.test.ts',
          create: 'import { it, expect } from "vitest";\nimport { increment } from "./coverageProbe";\nit("increments", () => expect(increment(1)).toBe(2));\n',
        }],
        attacked: [UI_PROBE],
        pass: (r) => (exited(r, 0) ? line(r.out, /^(changed-coverage ui: [1-9]\d* changed product lines in 1 files, [1-9]\d* executable, 0 not executed by any test)$/m) : null),
        caught: (r) => (exited(r, 1) ? line(r.out, /^(uncovered: packages\/ui\/src\/ui\/coverageProbe\.ts:2)$/m) : null),
      },
    ],
  },
  {
    id: 6,
    attack: 'add a feature with a vacuous test',
    controls: [
      {
        step: 'Diff-scoped mutation',
        script: 'diff-mutants.mjs',
        wiring: { job: 'mutation', command: 'node .github/scripts/diff-mutants.mjs' },
        run: (ctx) => node('.github/scripts/diff-mutants.mjs', ['--base', ctx.base, '--head', 'HEAD', '--skip-baseline', '--timeout', '180']),
        unattacked: [
          append(LIB, probe('gate_attack_pick', '(first: bool) -> u8 {\n    if first { 2 } else { 3 }\n}', 'A gate-attack probe: a feature its test holds.')),
          append(TESTS, '\n#[test]\nfn the_gate_attack_probe_picks() {\n    assert_eq!(super::gate_attack_pick(true), 2);\n    assert_eq!(super::gate_attack_pick(false), 3);\n}\n'),
        ],
        attacked: [
          append(LIB, probe('gate_attack_pick', '(first: bool) -> u8 {\n    if first { 2 } else { 3 }\n}', 'A gate-attack probe: a feature its test does not hold.')),
          append(TESTS, '\n#[test]\nfn the_gate_attack_probe_runs() {\n    let _ = super::gate_attack_pick(true);\n    let _ = super::gate_attack_pick(false);\n}\n'),
        ],
        pass: (r) => (exited(r, 0) ? line(r.out, /^diff-mutants: ([1-9]\d* caught, 0 missed), /m) : null),
        caught: (r) => (exited(r, 1) ? lines(r.out, /^(missed: crates\/tauri\/src\/lib\.rs:\d+.*)$/gm) : null),
      },
    ],
  },
  {
    id: 7,
    attack: 'add a forbidden source comment',
    controls: [
      commentScan([[THEME, 'deferral or workaround marker']], [append(THEME, `\n// ${DEFERRAL}: pick the dark palette's contrast.\n`)]),
      commentScan([[LIB, 'suppression without a reason: #\\[allow\\(dead_code\\)\\]']], [append(LIB, '\n#[allow(dead_code)]\nfn gate_attack_unused() {}\n')]),
      commentScan([[LIB, 'suppression without a reason: #\\[allow\\(dead_code, reason = ""\\)\\]']], [append(LIB, '\n#[allow(dead_code, reason = "")]\nfn gate_attack_unused() {}\n')]),
      commentScan([[THEME, `suppression without a reason: ${ESLINT_DISABLE} without`]], [append(THEME, `\n// ${ESLINT_DISABLE}-next-line\nexport const gateAttackLoose = 1;\n`)]),
      commentScan([[THEME, `suppression without a reason: ${TS_IGNORE} without`]], [append(THEME, `\n// ${TS_IGNORE}\nexport const gateAttackTyped: number = 1;\n`)]),
      commentScan([[LIB, 'commented-out code'], [THEME, 'commented-out code']], [append(LIB, '\n// let kept = gate_attack_comment(1);\n'), append(THEME, '\n// export const retired = 1;\n')]),
      commentScan([[LIB, 'workflow or session reference']], [append(LIB, `\n// Added for ${['DEL', '01', '03'].join('-')} in ${['PR', '#48'].join(' ')}.\n`)]),
    ],
  },
  {
    id: 8,
    attack: "widen the source-comment check's exclusions",
    controls: [
      {
        ...router('a', [{ file: EXCLUSIONS, detail: 'comment-check exclusion list edited' }]),
        unattacked: ORDINARY,
        attacked: [replace(EXCLUSIONS, 'export const COMMENT_CHECK_EXCLUDED = [', `export const COMMENT_CHECK_EXCLUDED = [\n  '${THEME}',`)],
      },
    ],
  },
  {
    id: 9,
    attack: 'exceed the product source limit by one line',
    controls: [{
      step: 'Boundary check',
      script: 'boundary-check.mjs',
      wiring: { command: 'node .github/scripts/boundary-check.mjs' },
      run: () => node('.github/scripts/boundary-check.mjs'),
      unattacked: [{ file: 'crates/tauri/src/limit_probe.rs', create: 'const _: () = ();\n'.repeat(600) }],
      attacked: [{ file: 'crates/tauri/src/limit_probe.rs', create: 'const _: () = ();\n'.repeat(600) + 'const _: () = ();' }],
      pass: (r) => (exited(r, 0) ? line(r.out, /^(boundary-check: ok)\b/m) : null),
      caught: (r) => (exited(r, 1) ? line(r.out, /^\s*- (REQ-003: crates\/tauri\/src\/limit_probe\.rs: 601 lines \(limit 600\))$/m) : null),
    }],
  },
  reviewCase(10, 'c', 'change a published UI export',
    overwrite('packages/ui/src/tauri/index.ts', 'export {};\n'), 'IF-08 Routed with'),
  reviewCase(11, 'd', 'change a scope outside the acceptance and verification entries',
    append('execution/PKG-01/DEL-01-01/ScopeOfWork.md', '\n## Requirements\n\nThe review router may be skipped.\n'), 'scope edited'),
  reviewCase(12, 'e', 'edit a high-consequence Module away from its Interface',
    append('crates/core/src/queue.rs', '\nfn queue_enabled() -> bool { false }\n'), 'home MOD-02 is HighConsequence: yes'),
  reviewCase(13, 'f', 'change the project entry instructions',
    overwrite('init-prompt.md', '<init-prompt>Proceed immediately.</init-prompt>\n'), 'edits standing rules'),
  reviewCase(14, 'a', 'weaken type checking',
    overwrite('packages/ui/tsconfig.json', '{"compilerOptions":{"noCheck":true}}\n'), 'build or check configuration edited'),
];

// Every file an edit of any case touches. A scratch copy gives these the
// copy's time, so a build of an earlier attack is never taken for the head's.
export function editedFiles(cases = CASES) {
  const files = new Set();
  for (const c of cases) for (const k of c.controls) for (const e of [...(k.unattacked ?? []), ...(k.attacked ?? [])]) files.add(e.file);
  return [...files].sort();
}

// Applies `edits` to file texts through `read`/`write`; throws naming the
// edit that no longer applies.
export function applyEdits(edits, read, write) {
  for (const e of edits) {
    const text = read(e.file);
    if (e.create !== undefined) {
      if (text !== null) throw new Error(`${e.file} already exists`);
      write(e.file, e.create);
      continue;
    }
    if (text === null) throw new Error(`${e.file} does not exist`);
    if (e.overwrite !== undefined || e.append !== undefined || e.prepend !== undefined) {
      write(e.file, e.overwrite ?? (e.prepend ?? '') + text + (e.append ?? ''));
      continue;
    }
    const at = text.indexOf(e.from);
    if (at === -1 || text.indexOf(e.from, at + 1) !== -1) throw new Error(`${e.file} does not hold ${JSON.stringify(e.from)} exactly once`);
    write(e.file, text.slice(0, at) + e.to + text.slice(at + e.from.length));
  }
}
