// Cases for the gate's reading of moved files: changed product lines count
// only what a move of a product file to a product file of the same kind
// adds; any other move, a copy, the unpaired part of a split or a rewrite
// below the threshold counts every line.
// `renameCases` runs in gate-del0102.test.mjs on scratch repositories (with
// cargo-mutants itself where it is installed); `renameAttacks` runs in
// gate-attacks.test.mjs on a copy of this repository.

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, describe, test } from 'node:test';
import { FORWARD_METADATA, commit, makeBaseRepo, read, runScript, sh, write } from './gate-test-repo.mjs';
import { cfgTestRanges, changedProductLines } from './changed-lines.mjs';
import { patchOf, patchPath } from './diff-mutants.mjs';
import { classify } from './gate-route.mjs';
import { changedFiles, renames } from './git-diff.mjs';

const row = (id, name) => `| ${id} | ${id} | - | - | PKG-02 | - | Rust library | exists | yes | \`${name}\` | - |`;
const STRUCTURE = [
  '### Modules, in dependency order',
  '',
  '| ModuleID | Name | Responsibility | Hides | StewardPackageID | DependsOn | Runtime | Standing | HighConsequence | Package | Notes |',
  '|---|---|---|---|---|---|---|---|---|---|---|',
  '| MOD-06 | Runtimes | - | - | PKG-04 | - | Separate processes | external | yes | - | - |',
  row('MOD-01', 'a'),
  row('MOD-02', 'b'),
  row('MOD-05', 'ui'),
  '',
  '### Outside the product partition',
  '',
  '| Root | What it is |',
  '|---|---|',
  '| (top-level files) | - |',
  '| `execution` | - |',
  '| `crates/a/tests` | - |',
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

const pkg = (name, deps = '') => `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n${deps}`;
// Distinct bodies, so git pairs each moved file with its own source only.
const fns = (stem, n) => Array.from({ length: n }, (_, i) => `pub fn ${stem}_${i}(x: u32) -> u32 {\n    x * ${i + 2} + ${stem.length}\n}\n`).join('\n');
const MOVED = fns('moved', 6);
const EDITED = `pub fn edited_pick(b: bool) -> u32 {\n    if b { 5 } else { 6 }\n}\n\n${fns('edited', 5)}`;
const KEPT = fns('kept', 6);
const TESTS = `use super::*;\n\npub fn helper_probe(x: u32) -> u32 {\n    x + 7\n}\n\n#[test]\nfn picks() {\n    assert_eq!(moved_0(1), 3);\n}\n`;
const OUTSIDE = `pub fn outside_probe(x: u32) -> u32 {\n    x + 9\n}\n\n${fns('outside', 4)}`;
const ONLY = fns('only', 5);
const UI = Array.from({ length: 8 }, (_, i) => `export function ui${i}(n: number): number {\n  return n * ${i + 2};\n}\n`).join('\n');

export const BASE = {
  'Cargo.toml': '[workspace]\nmembers = ["crates/a", "crates/b"]\nresolver = "2"\n',
  'execution/PRODUCT_STRUCTURE.md': STRUCTURE,
  'crates/a/Cargo.toml': pkg('a'),
  'crates/a/src/lib.rs': 'pub mod moved;\npub mod edited;\npub mod kept;\n#[cfg(test)]\nmod only;\n#[cfg(test)]\nmod tests;\n',
  'crates/a/src/moved.rs': MOVED,
  'crates/a/src/edited.rs': EDITED,
  'crates/a/src/kept.rs': KEPT,
  'crates/a/src/only.rs': ONLY,
  'crates/a/src/tests.rs': TESTS,
  'crates/a/tests/outside.rs': OUTSIDE,
  'crates/b/Cargo.toml': pkg('b', 'a = { path = "../a" }\n'),
  'crates/b/src/lib.rs': 'pub fn b_probe() -> u32 {\n    1\n}\n',
  'packages/ui/package.json': JSON.stringify({name:'ui',version:'0.1.0',files:['src']}),
  'packages/ui/src/old/calc.ts': UI,
};

const made = [];
function tempDir(prefix) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  made.push(dir);
  return dir;
}

// A scratch repository of `files`, committed: `{ dir, base }`.
export function scratchRepo(files = BASE) {
  const dir = tempDir('gate-rename-');
  for (const [file, text] of Object.entries(files)) write(dir, file, text);
  sh(dir, ['init', '-q']);
  return { dir, base: commit(dir, 'base') };
}

// A commit on `base` that moves (`[from, to]`), copies (`{ copy: [from, to] }`)
// and writes (`{ write: [file, text or edit] }`) files.
export function moveCommit(dir, base, steps) {
  sh(dir, ['checkout', '-q', '--detach', base]);
  for (const s of steps) {
    if (Array.isArray(s)) {
      fs.mkdirSync(path.dirname(path.join(dir, s[1])), { recursive: true });
      sh(dir, ['mv', s[0], s[1]]);
    } else if (s.copy) {
      write(dir, s.copy[1], read(dir, s.copy[0]));
    } else {
      const [file, edit] = s.write;
      write(dir, file, typeof edit === 'function' ? edit(fs.existsSync(path.join(dir, file)) ? read(dir, file) : '') : edit);
    }
  }
  return commit(dir, 'move');
}

const linesOf = (text) => text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
const every = (text) => Array.from({ length: linesOf(text) }, (_, i) => i + 1);
// The lines of an added Rust file the gate counts: all but #[cfg(test)] items.
const productLines = (text) => {
  const ranges = cfgTestRanges(text);
  return every(text).filter((n) => !ranges.some(([a, b]) => n >= a && n <= b));
};
const rustLines = (dir, base, head) => Object.fromEntries(changedProductLines({ root: dir, base, head }).files.map((f) => [f.path, f]));
const declare = (mods) => ({ write: ['crates/b/src/lib.rs', (t) => `${mods.map((m) => `pub mod ${m};\n`).join('')}${t}`] });

const hasCargoMutants = spawnSync('cargo', ['mutants', '--version'], { encoding: 'utf8' }).status === 0;
// `cargo mutants --list --json` of the checked-out `dir`, with `--in-diff`
// when given a patch: `[{ file, line, name }]` of every mutant listed.
function listMutants(dir, patch) {
  const args = ['mutants', '--list', '--json', '--colors', 'never'];
  if (patch !== undefined) {
    const file = path.join(tempDir('gate-rename-patch-'), 'changed.diff');
    fs.writeFileSync(file, patch);
    args.push('--in-diff', file);
  }
  const r = spawnSync('cargo', args, { cwd: dir, encoding: 'utf8', env: { ...process.env, CARGO_NET_OFFLINE: 'true', CARGO_TARGET_DIR: path.join(dir, 'target') } });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.doesNotMatch(r.stderr, /doesn't match source file|no Rust source files/);
  if (r.stdout.trim() === '') return [];
  return JSON.parse(r.stdout).map((m) => ({ file: m.file, line: Number(m.name.slice(m.file.length + 1).split(':')[0]), name: m.name }));
}
const onFile = (mutants, file) => mutants.filter((m) => m.file === file);
const lineOf = (m) => m.line;

export function renameCases() {
  after(() => {
    for (const dir of made.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
  });

  describe('a move counts only what it adds, when it moves a product file to one of the same kind', () => {
    const { dir, base } = scratchRepo();
    const mods = ['moved', 'edited', 'probe', 'helpers', 'outside', 'copy'];
    const EDIT = '    if b { 5 } else { 7 }';
    const head = moveCommit(dir, base, [
      ['crates/a/src/moved.rs', 'crates/b/src/moved.rs'],
      ['crates/a/src/edited.rs', 'crates/b/src/edited.rs'],
      { write: ['crates/b/src/edited.rs', (t) => t.replace('    if b { 5 } else { 6 }', EDIT)] },
      ['crates/a/src/tests.rs', 'crates/b/src/probe.rs'],
      ['crates/a/src/only.rs', 'crates/b/src/helpers.rs'],
      ['crates/a/tests/outside.rs', 'crates/b/src/outside.rs'],
      { copy: ['crates/a/src/kept.rs', 'crates/b/src/copy.rs'] },
      { write: ['crates/a/src/lib.rs', 'pub mod kept;\n'] },
      declare(mods),
      ['packages/ui/src/old/calc.ts', 'packages/ui/src/new/calc.ts'],
    ]);
    const files = rustLines(dir, base, head);
    const editLine = read(dir, 'crates/b/src/edited.rs').split('\n').indexOf(EDIT) + 1;

    test('git pairs every move, and no copy', () => {
      assert.deepEqual(renames(dir, base, head).map((r) => [r.from, r.path]).sort(), [
        ['crates/a/src/edited.rs', 'crates/b/src/edited.rs'],
        ['crates/a/src/moved.rs', 'crates/b/src/moved.rs'],
        ['crates/a/src/only.rs', 'crates/b/src/helpers.rs'],
        ['crates/a/src/tests.rs', 'crates/b/src/probe.rs'],
        ['crates/a/tests/outside.rs', 'crates/b/src/outside.rs'],
        ['packages/ui/src/old/calc.ts', 'packages/ui/src/new/calc.ts'],
      ]);
    });

    test('a product file moved unchanged adds no line; one moved with an edit adds that line', () => {
      assert.equal(files['crates/b/src/moved.rs'], undefined);
      assert.deepEqual(files['crates/b/src/edited.rs'].lines, [editLine]);
      assert.equal(files['crates/b/src/edited.rs'].from, 'crates/a/src/edited.rs');
      assert.equal(files['packages/ui/src/new/calc.ts'], undefined, 'an interface file moved within the package');
    });

    test('a test file, a test-only file or an outside test moved into a product Module counts every line', () => {
      for (const [file, text] of [['crates/b/src/probe.rs', TESTS], ['crates/b/src/helpers.rs', ONLY], ['crates/b/src/outside.rs', OUTSIDE]]) {
        assert.deepEqual(files[file]?.lines, productLines(text), file);
        assert.equal(files[file].from, undefined, file);
      }
    });

    test('a copy of a product file counts every line', () => {
      assert.deepEqual(files['crates/b/src/copy.rs'].lines, productLines(KEPT));
    });

    test('routing still sees the old path and the new, and tests both crates', () => {
      const r = classify({ root: dir, base, head });
      for (const f of ['crates/a/src/moved.rs', 'crates/b/src/moved.rs', 'packages/ui/src/old/calc.ts', 'packages/ui/src/new/calc.ts']) assert.ok(r.changedFiles.includes(f), f);
      assert.deepEqual(r.rustPackages, ['a', 'b']);
      assert.deepEqual(changedFiles(dir, base, head).filter((c) => c.path.endsWith('moved.rs')).map((c) => [c.path, c.status]), [['crates/a/src/moved.rs', 'D'], ['crates/b/src/moved.rs', 'A']]);
    });

    test('the mutation patch adds exactly the counted lines', () => {
      const patch = patchOf([files['crates/b/src/edited.rs']], (f) => read(dir, f));
      assert.equal(patch, `--- "a/crates/b/src/edited.rs"\t\n+++ "b/crates/b/src/edited.rs"\t\n@@ -${editLine - 1},0 +${editLine},1 @@\n+${EDIT}\n`);
      const runs = patchOf([{ path: 'x.rs', lines: [1, 2, 4] }], () => 'a\nb\nc\nd\n');
      assert.equal(runs, '--- "a/x.rs"\t\n+++ "b/x.rs"\t\n@@ -0,0 +1,2 @@\n+a\n+b\n@@ -1,0 +4,1 @@\n+d\n');
    });

    test('cargo-mutants lists mutants of the counted lines only', { skip: !hasCargoMutants && 'cargo-mutants is not installed' }, () => {
      sh(dir, ['checkout', '-q', '--detach', head]);
      const changed = changedProductLines({ root: dir, base, head, kinds: ['rust'] });
      const listed = listMutants(dir, patchOf(changed.files, (f) => read(dir, f)));
      const all = listMutants(dir);
      assert.deepEqual(onFile(listed, 'crates/b/src/moved.rs'), [], 'a pure move');
      assert.ok(onFile(all, 'crates/b/src/moved.rs').length > 0);
      const edited = onFile(listed, 'crates/b/src/edited.rs');
      assert.ok(edited.length > 0 && edited.every((m) => lineOf(m) === editLine), edited.map((m) => m.name).join('\n'));
      assert.ok(onFile(all, 'crates/b/src/edited.rs').some((m) => lineOf(m) !== editLine));
      for (const file of ['crates/b/src/probe.rs', 'crates/b/src/outside.rs', 'crates/b/src/copy.rs']) {
        assert.ok(onFile(all, file).length > 0, file);
        assert.deepEqual(onFile(listed, file), onFile(all, file), file);
      }
      assert.deepEqual(listMutants(dir, ''), [], 'nothing changed');
    });
  });

  describe('a move git does not pair, or whose source the merge base cannot place, counts every line', () => {
    test('a rewrite below the similarity threshold', () => {
      const { dir, base } = scratchRepo();
      const rewrite = MOVED.replace(/x \* (\d)/g, 'x * $1 + 1');
      const head = moveCommit(dir, base, [['crates/a/src/moved.rs', 'crates/b/src/moved.rs'], { write: ['crates/b/src/moved.rs', rewrite] }, declare(['moved'])]);
      assert.deepEqual(renames(dir, base, head).filter((r) => r.path === 'crates/b/src/moved.rs'), []);
      assert.deepEqual(rustLines(dir, base, head)['crates/b/src/moved.rs'].lines, every(rewrite));
    });

    test('a file split in halves, neither paired with it, counts every line of both', () => {
      const { dir, base } = scratchRepo();
      const half = MOVED.split('\n\n');
      const one = `${half.slice(0, 3).join('\n\n')}\n`;
      const two = half.slice(3).join('\n\n');
      const head = moveCommit(dir, base, [['crates/a/src/moved.rs', 'crates/b/src/one.rs'], { write: ['crates/b/src/one.rs', one] }, { write: ['crates/b/src/two.rs', two] }, declare(['one', 'two'])]);
      const files = rustLines(dir, base, head);
      assert.deepEqual(files['crates/b/src/one.rs'].lines, every(one));
      assert.deepEqual(files['crates/b/src/two.rs'].lines, every(two));
    });

    test('a Rust file moved to an interface path', () => {
      const { dir, base } = scratchRepo();
      const head = moveCommit(dir, base, [['crates/a/src/moved.rs', 'packages/ui/src/moved.ts']]);
      assert.equal(renames(dir, base, head).length, 1);
      assert.deepEqual(rustLines(dir, base, head)['packages/ui/src/moved.ts'].lines, every(MOVED));
    });

    test('a merge base whose product structure is missing or does not parse', () => {
      for (const structure of [null, '### Modules, in dependency order\n\n| ModuleID |\n|---|\n| MOD-01 |\n']) {
        const files = { ...BASE };
        if (structure === null) delete files['execution/PRODUCT_STRUCTURE.md'];
        else files['execution/PRODUCT_STRUCTURE.md'] = structure;
        const { dir, base } = scratchRepo(files);
        const head = moveCommit(dir, base, [['crates/a/src/moved.rs', 'crates/b/src/moved.rs'], { write: ['execution/PRODUCT_STRUCTURE.md', STRUCTURE] }, declare(['moved'])]);
        assert.deepEqual(rustLines(dir, base, head)['crates/b/src/moved.rs'].lines, every(MOVED), String(structure));
      }
    });

    test('a merge base with an unclaimed crate gives no move credit; an unbound head still fails', () => {
      const manifest = 'Cargo.toml';
      const broken = BASE[manifest].replace('"crates/b"', '"crates/b", "crates/extra"');
      const { dir, base } = scratchRepo({
        ...BASE,
        [manifest]: broken,
        'crates/extra/Cargo.toml': pkg('extra'),
        'crates/extra/src/lib.rs': KEPT,
      });
      const to = 'crates/b/src/moved.rs';
      const head = moveCommit(dir, base, [
        ['crates/a/src/moved.rs', to],
        { write: [manifest, BASE[manifest]] },
        { write: ['crates/a/src/lib.rs', (t) => t.replace('pub mod moved;', '')] },
        declare(['moved']),
      ]);
      assert.ok(renames(dir, base, head).some((r) => r.path === to));
      assert.deepEqual(rustLines(dir, base, head)[to].lines, every(MOVED));
      const invalid = moveCommit(dir, head, [{ write: [manifest, broken] }]);
      assert.throws(() => rustLines(dir, head, invalid), /no Module claims extra/);
    });

    test('a source outside every Module at the merge base that the head structure would place', () => {
      const files = { ...BASE, 'tools/gen.rs': MOVED.replace(/moved/g, 'tool') };
      const { dir, base } = scratchRepo(files);
      const head = moveCommit(dir, base, [['tools/gen.rs', 'crates/b/src/gen.rs'], declare(['gen'])]);
      assert.deepEqual(rustLines(dir, base, head)['crates/b/src/gen.rs'].lines, every(files['tools/gen.rs']));
    });
  });

  describe('a move takes no credit for test code or a change it cannot read', () => {
    const scenario = (extra, steps) => {
      const { dir, base } = scratchRepo({ ...BASE, ...extra });
      return { dir, base, head: moveCommit(dir, base, steps) };
    };
    const A_LIB = BASE['crates/a/src/lib.rs'];

    test('a platform-specific product move counts only its edit on every host', () => {
      const platforms = ['windows', 'macos', 'linux'];
      const files = { ...BASE };
      for (const os of platforms) {
        files['crates/a/src/lib.rs'] += `#[cfg(target_os = "${os}")]\n#[path = "${os}.rs"]\nmod platform;\n`;
        files[`crates/a/src/${os}.rs`] = fns(os, 6);
      }
      const { dir, base } = scratchRepo(files);
      const head = moveCommit(dir, base, [
        { write: ['crates/a/src/lib.rs', A_LIB] },
        ...platforms.flatMap((os) => {
          const to = `crates/b/src/${os}.rs`;
          return [[`crates/a/src/${os}.rs`, to], { write: [to, (t) => t + 'pub fn added() {}\n'] }];
        }),
        declare(platforms),
      ]);
      const moved = rustLines(dir, base, head);
      for (const os of platforms) {
        const from = `crates/a/src/${os}.rs`;
        const file = moved[`crates/b/src/${os}.rs`];
        assert.deepEqual(file.lines, [linesOf(files[from]) + 1], os);
        assert.equal(file.from, from);
      }
    });

    test('production on another platform outweighs a local test declaration', () => {
      const lib = A_LIB + '#[cfg(any(test, windows))]\nmod shared;\n#[cfg(all(test, windows))]\nmod checks;\n';
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': lib, 'crates/a/src/shared.rs': fns('shared', 5), 'crates/a/src/checks.rs': fns('checks', 5) },
        ['shared', 'checks'].map((name) => ({ write: [`crates/a/src/${name}.rs`, (t) => t + 'pub fn added() {}\n'] })),
      );
      const files = rustLines(dir, base, head);
      assert.deepEqual(files['crates/a/src/shared.rs'].lines, [linesOf(fns('shared', 5)) + 1]);
      assert.equal(files['crates/a/src/checks.rs'], undefined);
    });

    test('a file only a #[cfg(test)] module reaches, by #[path], is test-only and counts every line moved', () => {
      const deep = fns('deep', 6);
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': `${A_LIB}#[cfg(test)]\nmod harness;\n`, 'crates/a/src/harness.rs': '#[path = "fixtures/deep.rs"]\nmod deep;\n', 'crates/a/src/fixtures/deep.rs': deep },
        [['crates/a/src/fixtures/deep.rs', 'crates/b/src/deep.rs'], declare(['deep'])],
      );
      const edited = moveCommit(dir, base, [{ write: ['crates/a/src/fixtures/deep.rs', (t) => t + '\n'] }]);
      assert.equal(rustLines(dir, base, edited)['crates/a/src/fixtures/deep.rs'], undefined);
      assert.ok(renames(dir, base, head).some((r) => r.path === 'crates/b/src/deep.rs'));
      assert.deepEqual(rustLines(dir, base, head)['crates/b/src/deep.rs'].lines, every(deep));
    });

    test('an uncompiled file moved into a crate counts every line', () => {
      const { dir, base, head } = scenario({ 'crates/a/src/orphan.rs': fns('orphan', 6) }, [['crates/a/src/orphan.rs', 'crates/b/src/orphan.rs'], declare(['orphan'])]);
      assert.deepEqual(rustLines(dir, base, head)['crates/b/src/orphan.rs'].lines, every(fns('orphan', 6)));
    });

    test('lines a move takes out of an inline #[cfg(test)] item count', () => {
      const mixed = `${fns('mixed', 4)}\n#[cfg(test)]\npub mod helpers {\n    pub fn helper_a(x: u32) -> u32 {\n        x + 11\n    }\n}\n`;
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': `pub mod mixed;\n${A_LIB}`, 'crates/a/src/mixed.rs': mixed },
        [['crates/a/src/mixed.rs', 'crates/b/src/mixed.rs'], { write: ['crates/b/src/mixed.rs', (t) => t.replace('#[cfg(test)]\n', '')] }, declare(['mixed'])],
      );
      const at = read(dir, 'crates/b/src/mixed.rs').split('\n').indexOf('pub mod helpers {') + 1;
      const f = rustLines(dir, base, head)['crates/b/src/mixed.rs'];
      assert.equal(f.from, 'crates/a/src/mixed.rs');
      assert.deepEqual(f.lines, [at, at + 1, at + 2, at + 3, at + 4]);
    });

    test('a file gated on test as a whole and ungated by the move counts every line', () => {
      for (const attr of ['#![cfg(test)]', '#![cfg(all(unix, test))]']) {
        const gated = `${attr}\n\n${fns('gated', 6)}`;
        const { dir, base, head } = scenario(
          { 'crates/a/src/lib.rs': `pub mod gated;\n${A_LIB}`, 'crates/a/src/gated.rs': gated },
          [['crates/a/src/gated.rs', 'crates/b/src/gated.rs'], { write: ['crates/b/src/gated.rs', (t) => t.replace(`${attr}\n\n`, '')] }, declare(['gated'])],
        );
        assert.ok(renames(dir, base, head).some((r) => r.path === 'crates/b/src/gated.rs'), attr);
        assert.deepEqual(rustLines(dir, base, head)['crates/b/src/gated.rs'].lines, every(fns('gated', 6)), attr);
      }
    });

    test('a file only a parent gated on test as a whole declares, moved unchanged, counts every line', () => {
      const child = fns('child', 6);
      const kid = fns('kid', 6);
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': `pub mod parent;\n${A_LIB}`, 'crates/a/src/parent.rs': '#![cfg(test)]\n\npub mod child;\n#[path = "../kid.rs"]\npub mod kid;\n', 'crates/a/src/parent/child.rs': child, 'crates/a/src/kid.rs': kid },
        [['crates/a/src/parent/child.rs', 'crates/b/src/child.rs'], ['crates/a/src/kid.rs', 'crates/b/src/kid.rs'], declare(['child', 'kid'])],
      );
      assert.deepEqual(renames(dir, base, head).filter((r) => r.added.length === 0).map((r) => r.path).sort(), ['crates/b/src/child.rs', 'crates/b/src/kid.rs']);
      const files = rustLines(dir, base, head);
      assert.deepEqual(files['crates/b/src/child.rs'].lines, every(child));
      assert.deepEqual(files['crates/b/src/kid.rs'].lines, every(kid));
    });

    test('a move whose change holds a NUL byte counts every line', () => {
      const nul = `// a marker \0 byte\n${fns('nul', 16)}`;
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': `pub mod nul;\n${A_LIB}`, 'crates/a/src/nul.rs': nul },
        [['crates/a/src/nul.rs', 'crates/b/src/nul.rs'], { write: ['crates/b/src/nul.rs', (t) => t.replace('// a marker \0 byte\n', '').replace('x * 4 + 3', 'x * 4 + 30')] }, declare(['nul'])],
      );
      assert.equal(renames(dir, base, head).find((r) => r.path === 'crates/b/src/nul.rs')?.binary, true);
      assert.deepEqual(rustLines(dir, base, head)['crates/b/src/nul.rs'].lines, every(read(dir, 'crates/b/src/nul.rs')));
    });

    test('an uneven split counts only the extracted lines: the paired part takes credit, the unpaired part counts every line', () => {
      const long = fns('long', 20);
      const tail = 'pub fn long_19(x: u32) -> u32 {\n    x * 21 + 4\n}\n';
      const { dir, base, head } = scenario(
        { 'crates/a/src/lib.rs': `pub mod long;\n${A_LIB}`, 'crates/a/src/long.rs': long },
        [['crates/a/src/long.rs', 'crates/b/src/long.rs'], { write: ['crates/b/src/long.rs', (t) => t.replace(`\n${tail}`, '')] }, { write: ['crates/b/src/tail.rs', tail] }, declare(['long', 'tail'])],
      );
      const files = rustLines(dir, base, head);
      assert.ok(renames(dir, base, head).some((r) => r.path === 'crates/b/src/long.rs'));
      assert.equal(files['crates/b/src/long.rs'], undefined);
      assert.deepEqual(files['crates/b/src/tail.rs'].lines, every(tail));
    });

    test('git skipping rename detection fails under any locale, and UTF-8 names still pair', () => {
      const edit = (file, from, to) => ({ write: [file, (t) => t.replace(from, to)] });
      const { dir, base, head } = scenario({ 'crates/a/src/\u00fcn\u00ef.rs': fns('uni', 6) }, [
        ['crates/a/src/moved.rs', 'crates/b/src/moved.rs'], edit('crates/b/src/moved.rs', 'x * 2 + 5', 'x * 2 + 50'),
        ['crates/a/src/kept.rs', 'crates/b/src/kept.rs'], edit('crates/b/src/kept.rs', 'x * 2 + 4', 'x * 2 + 40'),
        ['crates/a/src/\u00fcn\u00ef.rs', 'crates/b/src/\u00fcn\u00ef.rs'], edit('crates/b/src/\u00fcn\u00ef.rs', 'x * 2 + 3', 'x * 2 + 30'),
      ]);
      const keys = ['LANG', 'LC_ALL', 'LANGUAGE', 'LC_MESSAGES'];
      const saved = Object.fromEntries(keys.map((k) => [k, process.env[k]]));
      try {
        Object.assign(process.env, { LANG: 'fr_FR.UTF-8', LC_ALL: 'fr_FR.UTF-8', LANGUAGE: 'fr', LC_MESSAGES: 'fr_FR.UTF-8' });
        assert.throws(() => renames(dir, base, head, { limit: 1 }), /^Error: git skipped rename detection: .*rename detection was skipped/s);
        assert.deepEqual(renames(dir, base, head).map((r) => r.path).sort(), ['crates/b/src/kept.rs', 'crates/b/src/moved.rs', 'crates/b/src/\u00fcn\u00ef.rs']);
      } finally {
        for (const k of keys) if (saved[k] === undefined) delete process.env[k]; else process.env[k] = saved[k];
      }
    });

    test('a patch names every file as cargo-mutants reads it, and refuses a name it cannot', () => {
      assert.equal(patchPath('a/x.rs'), '"a/x.rs"\t');
      assert.equal(patchPath('a/q"b\\c\td\ne f\u00fc.rs'), '"a/q\\"b\\\\c\\td\\ne f\u00fc.rs"\t');
      for (const bad of ['a/x\ry.rs', 'a/x\u0001y.rs', 'a/x\u007fy.rs']) assert.throws(() => patchPath(bad), /control character/, JSON.stringify(bad));
    });

    test('cargo-mutants mutates every counted line of a file whatever its name', { skip: !hasCargoMutants && 'cargo-mutants is not installed' }, () => {
      const names = ['new module', 'q"uote', 'back\\slash', 'tab\tx', '\u00fcn\u00ef', 'line\nbreak', 'plain'];
      const files = names.map((n) => `crates/b/src/${n}.rs`);
      const decls = names.map((n, i) => `#[path = ${JSON.stringify(`${n}.rs`)}]\npub mod odd${i};\n`).join('');
      const { dir, base, head } = scenario({}, [...names.map((n, i) => ({ write: [files[i], fns(`odd${i}`, 2)] })), { write: ['crates/b/src/lib.rs', (t) => decls + t] }]);
      sh(dir, ['checkout', '-q', '--detach', head]);
      const changed = changedProductLines({ root: dir, base, head, kinds: ['rust'] });
      for (const f of files) assert.ok(changed.files.some((c) => c.path === f), JSON.stringify(f));
      const listed = listMutants(dir, patchOf(changed.files, (f) => read(dir, f)));
      const all = listMutants(dir);
      for (const f of files) {
        assert.ok(onFile(all, f).length > 0, JSON.stringify(f));
        assert.deepEqual(onFile(listed, f), onFile(all, f), JSON.stringify(f));
      }
    });
  });
}

// A stand-in `cargo` that keeps each `--in-diff` patch it is given.
function patchCapture() {
  const dir = tempDir('gate-rename-cargo-');
  write(dir, 'cargo', `#!/usr/bin/env node\nconst fs = require('fs');\n${FORWARD_METADATA}\nconst a = process.argv.slice(2);\nconst i = a.indexOf('--in-diff');\nif (i !== -1) fs.appendFileSync(${JSON.stringify(path.join(dir, 'patches.txt'))}, fs.readFileSync(a[i + 1], 'utf8'));\nprocess.exit(0);\n`);
  fs.chmodSync(path.join(dir, 'cargo'), 0o755);
  return { env: { PATH: `${dir}${path.delimiter}${process.env.PATH}` }, patches: () => (fs.existsSync(path.join(dir, 'patches.txt')) ? read(dir, 'patches.txt') : '') };
}

const LIB = 'crates/tauri/src/lib.rs';
const ADDED_FN = '\npub fn gate_attack_moved(n: u8) -> u8 {\n    n.wrapping_mul(3)\n}\n';

export function renameAttacks() {
  after(() => {
    for (const dir of made.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
  });

  describe('moving code into product code does not hide it from coverage or mutation', () => {
    // The base repository itself: a local clone of it can race the gc its
    // first commit starts.
    const repo = makeBaseRepo();
    const base = sh(repo, ['rev-parse', 'HEAD']).trim();
    const declareIn = (mod) => ({ write: [LIB, (t) => `${t}\nmod ${mod};\n`] });
    // Runs coverage as if every line of each added or modified Rust file were
    // executable and no test ran it, and mutation with a cargo that keeps its
    // patch, on `head`.
    const gate = (head) => {
      sh(repo, ['checkout', '-q', '--detach', head]);
      const lcov = path.join(tempDir('gate-rename-lcov-'), 'none.lcov');
      const rs = changedFiles(repo, base, head).filter((c) => c.status !== 'D' && c.path.endsWith('.rs')).map((c) => c.path);
      fs.writeFileSync(lcov, rs.map((f) => `SF:${path.join(repo, f)}\n${every(read(repo, f)).map((n) => `DA:${n},0\n`).join('')}end_of_record\n`).join(''));
      const cov = runScript('changed-coverage.mjs', ['--base', base, '--head', head, '--root', repo, '--scope', 'rust', '--lcov-rust', lcov]);
      const cargo = patchCapture();
      const mut = runScript('diff-mutants.mjs', ['--base', base, '--head', head, '--root', repo, '--rust-packages', 'stub', '--skip-baseline'], repo, cargo.env);
      const uncovered = (file) => [...cov.stdout.matchAll(/^uncovered: (.+):(\d+)$/gm)].filter((m) => m[1] === file).map((m) => Number(m[2]));
      return { cov, mut, uncovered, patch: cargo.patches(), changed: Object.fromEntries(changedProductLines({ root: repo, base, head, kinds: ['rust'] }).files.map((f) => [f.path, f])) };
    };
    const patchLines = (patch, file) => {
      const out = [];
      for (const section of patch.split(/^(?=--- )/m).filter((s) => s.startsWith(`--- ${patchPath(`a/${file}`)}\n`))) {
        for (const m of section.matchAll(/^@@ -\d+,0 \+(\d+),(\d+) @@$/gm)) for (let n = 0; n < Number(m[2]); n += 1) out.push(Number(m[1]) + n);
      }
      return out;
    };
    const attacks = [
      ['renaming a test file into a product module', 'crates/tauri/src/tests.rs', 'crates/tauri/src/probe.rs', () => [['crates/tauri/src/tests.rs', 'crates/tauri/src/probe.rs'], { write: [LIB, (t) => t.replace('#[cfg(test)]\nmod tests;\n', 'mod probe;\n')] }]],
      ['renaming an outside test into a product module', 'crates/adapters/tests/contained_limits_props.rs', 'crates/tauri/src/props.rs', () => [['crates/adapters/tests/contained_limits_props.rs', 'crates/tauri/src/props.rs'], declareIn('props')]],
      ['copying a product file', null, 'crates/tauri/src/commands_copy.rs', () => [{ copy: ['crates/tauri/src/commands.rs', 'crates/tauri/src/commands_copy.rs'] }, declareIn('commands_copy')]],
    ];
    for (const [what, from, to, steps] of attacks) {
      test(`${what} counts every product line of it`, () => {
        const head = moveCommit(repo, base, steps());
        if (from) assert.ok(renames(repo, base, head).some((r) => r.from === from && r.path === to), 'git pairs the move');
        const want = productLines(read(repo, to));
        const r = gate(head);
        assert.deepEqual(r.changed[to]?.lines, want);
        assert.equal(r.cov.status, 1, r.cov.stdout + r.cov.stderr);
        assert.deepEqual(r.uncovered(to), want);
        assert.equal(r.mut.status, 0, r.mut.stdout + r.mut.stderr);
        assert.deepEqual(patchLines(r.patch, to), want);
      });
    }

    test('moving a product file across crates with an untested function added counts only that function', () => {
      const to = 'crates/mcp/src/tauri_commands.rs';
      const head = moveCommit(repo, base, [['crates/tauri/src/commands.rs', to], { write: [to, (t) => t + ADDED_FN] }]);
      const text = read(repo, to);
      const at = linesOf(text) - linesOf(ADDED_FN) + 1;
      const want = Array.from({ length: linesOf(ADDED_FN) }, (_, i) => at + i);
      const r = gate(head);
      assert.deepEqual(r.changed[to].lines, want);
      assert.equal(r.changed[to].from, 'crates/tauri/src/commands.rs');
      assert.equal(r.cov.status, 1, r.cov.stdout + r.cov.stderr);
      assert.deepEqual(r.uncovered(to), want);
      assert.deepEqual(patchLines(r.patch, to), want);
    });

    test('moving a product file unchanged counts nothing', () => {
      const head = moveCommit(repo, base, [['crates/tauri/src/commands.rs', 'crates/mcp/src/tauri_commands.rs']]);
      const r = gate(head);
      assert.deepEqual(r.changed, {});
      assert.equal(r.cov.status, 0, r.cov.stdout + r.cov.stderr);
      assert.equal(r.mut.stdout, 'diff-mutants: no changed Rust product lines\n');
      assert.equal(r.patch, '');
    });
  });
}
