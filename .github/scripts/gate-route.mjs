#!/usr/bin/env node
// Gate route (Node 24, zero dependencies): chooses the route of `harness` for
// a commit pair and the Rust packages whose fast tests run, from the Cargo
// build graph at the head.
//
//   node .github/scripts/gate-route.mjs [--base <rev>] [--head <rev>] [--root <dir>] [--json] [--github-output <file>]
//
// Without a usable pair (no base, a commit that cannot be read, no change)
// the route is `engine`, which runs every step.

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { cargoDependencies } from './dependency-rules.mjs';
import { changedFiles, showFile } from './git-diff.mjs';
import { resolvePair } from './changed-lines.mjs';

export const STRUCTURE_FILE = 'execution/PRODUCT_STRUCTURE.md';
export const ENGINE_CRATE = 'chirality-engine';
export const CORE_CRATE = 'chirality-engine-core';
const BINDINGS = 'the bindings crate';

// Under packages/ui but taken by the engine route: generated bindings, their
// barrel and generator, the dependency manifests, and files Rust tests read
// (the IPC command list for IF-07, the engine's exported data).
const UI_ENGINE_PATHS = [
  'packages/ui/src/engine/bindings/',
  'packages/ui/src/engine/types.ts',
  'packages/ui/scripts/bindings-index.mjs',
  'packages/ui/package.json',
  'packages/ui/package-lock.json',
  'packages/ui/src/engine/commands.ts',
  'packages/ui/src/testing/engine-data/',
];
// Files whose change runs bindings zero-drift besides the bindings crate's tests.
const BINDINGS_PATHS = UI_ENGINE_PATHS.slice(0, 5);
// UI files whose Rust readers are in one crate; the bindings and their barrel
// and generator are read by whichever crate `bindingsCrate` names.
const UI_RUST_READERS = [
  ['packages/ui/src/engine/bindings/', BINDINGS],
  ['packages/ui/src/engine/types.ts', BINDINGS],
  ['packages/ui/scripts/bindings-index.mjs', BINDINGS],
  ['packages/ui/src/testing/engine-data/', ENGINE_CRATE],
  ['packages/ui/src/engine/commands.ts', 'chirality-engine-tauri'],
];

const under = (file, prefix) => (prefix.endsWith('/') ? file.startsWith(prefix) : file === prefix);

export function isDocFile(file) {
  if (!file.includes('/')) return file.endsWith('.md') || file.startsWith('LICENSE');
  if (/^docs\/(?:[^/]+\/)*[^/]+\.md$/.test(file)) return true;
  return /^execution\/PKG-[^/]+\/(?:[^/]+\/)*[^/]+\.(?:md|ya?ml)$/.test(file);
}

export function isInterfaceFile(file) {
  return file.startsWith('packages/ui/') && !UI_ENGINE_PATHS.some((p) => under(file, p));
}

// The route of a list of changed paths, with the path that decided it.
export function routeOf(files) {
  if (files.length === 0) return { route: 'engine', reason: 'no changed files' };
  let structure = false;
  let ui = false;
  for (const f of files) {
    if (isDocFile(f)) continue;
    if (f === STRUCTURE_FILE) structure = true;
    else if (isInterfaceFile(f)) ui = true;
    else return { route: 'engine', reason: `${f} is engine-route` };
  }
  if (structure && ui) return { route: 'engine', reason: `${STRUCTURE_FILE} with packages/ui code` };
  if (structure) return { route: 'structure', reason: `${STRUCTURE_FILE} and docs only` };
  if (ui) return { route: 'interface', reason: 'packages/ui code (outside bindings, manifests and Rust-read files) and docs only' };
  return { route: 'doc', reason: 'docs only' };
}

const crateDir = (p) => path.posix.normalize(p).replace(/\/+$/, '') || '.';
// Development dependencies build the tests this route runs, so they are edges here.
const withDevDependencies = (text) => text.replace(/^(\s*\[\s*(?:target\s*\.\s*(?:"[^"]*"|'[^']*'|[^\].]+)\s*\.\s*)?)dev-dependencies\b/gm, '$1dependencies');

// The workspace at `rev`: `[{ name, dir, deps: [name] }]`, in member order. A
// member's `name.workspace = true` takes its path from the root's
// `[workspace.dependencies]`.
export function workspaceAt(read) {
  const rootToml = read('Cargo.toml');
  if (rootToml === null) return [];
  const members = /members\s*=\s*\[([^\]]*)\]/m.exec(rootToml)?.[1] ?? '';
  const dirs = [...members.matchAll(/"([^"]+)"/g)].map((m) => crateDir(m[1]));
  const inherited = new Map(cargoDependencies(rootToml).filter((d) => d.path).map((d) => [d.name, crateDir(d.path)]));
  const crates = dirs.map((dir) => {
    const text = read(`${dir}/Cargo.toml`) ?? '';
    const pkg = /^\s*\[package\]\s*$([\s\S]*?)(?=^\s*\[|$(?![\s\S]))/m.exec(text)?.[1] ?? '';
    const name = /^\s*name\s*=\s*"([^"]+)"/m.exec(pkg)?.[1] ?? path.posix.basename(dir);
    const pathDeps = cargoDependencies(withDevDependencies(text))
      .map((d) => (d.path ? crateDir(path.posix.join(dir, d.path)) : d.workspace ? inherited.get(d.name) : null))
      .filter(Boolean);
    return { name, dir, pathDeps };
  });
  return crates.map((c) => ({ name: c.name, dir: c.dir, deps: crates.filter((o) => o !== c && c.pathDeps.includes(o.dir)).map((o) => o.name) }));
}

// `seeds` and every workspace crate that depends on one of them, in member order.
export function dependents(workspace, seeds) {
  const out = new Set(seeds);
  let grew = true;
  while (grew) {
    grew = false;
    for (const c of workspace) {
      if (!out.has(c.name) && c.deps.some((d) => out.has(d))) {
        out.add(c.name);
        grew = true;
      }
    }
  }
  return workspace.map((c) => c.name).filter((n) => out.has(n));
}

// The crate whose `export_bindings` writes the generated bindings: the core
// crate once the workspace has one, the engine crate until then.
export function bindingsCrate(workspace) {
  return workspace.some((c) => c.name === CORE_CRATE) ? CORE_CRATE : ENGINE_CRATE;
}

// The Rust packages whose fast tests an engine-route change runs.
export function rustPackagesFor(workspace, files) {
  const all = workspace.map((c) => c.name);
  const seeds = new Set();
  for (const f of files) {
    if (isDocFile(f) || f === STRUCTURE_FILE || isInterfaceFile(f)) continue;
    const crate = workspace.find((c) => f.startsWith(`${c.dir}/`));
    const reader = UI_RUST_READERS.find(([p]) => under(f, p));
    if (crate) seeds.add(crate.name);
    else if (reader) seeds.add(reader[1] === BINDINGS ? bindingsCrate(workspace) : reader[1]);
    else return all;
  }
  const picked = dependents(workspace, [...seeds]);
  return picked.length > 0 ? picked : all;
}

function engineRoute(workspace, reason, files) {
  const rustPackages = files ? rustPackagesFor(workspace, files) : workspace.map((c) => c.name);
  const bindings = !files || rustPackages.includes(bindingsCrate(workspace)) || files.some((f) => BINDINGS_PATHS.some((p) => under(f, p)));
  const gateScripts = !files || files.some((f) => f.startsWith('.github/'));
  return { route: 'engine', reason, rust: true, rustPackages, ui: true, bindings, thinPath: 'all', gateScripts };
}

const ROUTES = {
  doc: { rust: false, rustPackages: [], ui: false, bindings: false, thinPath: 'none', gateScripts: false },
  structure: { rust: false, rustPackages: [], ui: false, bindings: false, thinPath: 'none', gateScripts: false },
  interface: { rust: false, rustPackages: [], ui: true, bindings: false, thinPath: 'mod05', gateScripts: false },
};

// The steps each route runs, by the names `harness` gives them.
export function stepsOf(result) {
  const steps = ['safety scan', 'boundary check', 'router report', 'warrant check'];
  if (result.ui) steps.push('ui install', 'ui typecheck', 'ui tests with changed-line coverage', 'consumer check');
  if (result.gateScripts) steps.push('gate script tests');
  if (result.rust) steps.push('clippy', `rust tests with changed-line coverage (${result.rustPackages.join(', ')})`, 'diff-scoped mutation (on push to main)');
  if (result.bindings) steps.push('bindings zero-drift');
  if (result.thinPath !== 'none') steps.push(`thin path (${result.thinPath})`);
  return steps;
}

export function classify({ root = process.cwd(), base, head }) {
  const atHead = (rev) => (file) => {
    if (rev) return showFile(root, rev, file);
    try {
      return fs.readFileSync(path.join(root, file), 'utf8');
    } catch {
      return null;
    }
  };
  let pair = null;
  let fallback = null;
  if (!base || !head) {
    fallback = 'no commit pair (a dispatch, or a push with no prior commit)';
  } else {
    try {
      pair = resolvePair(root, base, head);
    } catch {
      fallback = `commits ${base} and ${head} cannot both be read`;
    }
  }
  if (!pair) {
    // The checked-out tree is the head's.
    const workspace = workspaceAt(atHead(null));
    return { ...engineRoute(workspace, fallback, null), base: null, head: null, mergeBase: null, changedFiles: [] };
  }
  const files = changedFiles(root, pair.mergeBase, pair.head).map((c) => c.path);
  const { route, reason } = routeOf(files);
  const body = route === 'engine' ? engineRoute(workspaceAt(atHead(pair.head)), reason, files.length > 0 ? files : null) : { route, reason, ...ROUTES[route] };
  return { ...body, base: pair.base, head: pair.head, mergeBase: pair.mergeBase, changedFiles: files };
}

export function renderText(result) {
  return [
    `route: ${result.route} (${result.reason})`,
    `base: ${result.base ?? '-'}`,
    `head: ${result.head ?? '-'}`,
    `changed files: ${result.changedFiles.length}`,
    `rust packages: ${result.rustPackages.join(' ') || '-'}`,
    `ui: ${result.ui}`,
    `bindings zero-drift: ${result.bindings}`,
    `thin path: ${result.thinPath}`,
    `gate script tests: ${result.gateScripts}`,
    `steps: ${stepsOf(result).join('; ')}`,
  ].join('\n') + '\n';
}

export function githubOutput(result) {
  return [
    `route=${result.route}`,
    `rust=${result.rust}`,
    `rust_packages=${result.rustPackages.join(' ')}`,
    `ui=${result.ui}`,
    `bindings=${result.bindings}`,
    `thin_path=${result.thinPath}`,
    `gate_scripts=${result.gateScripts}`,
    `base=${result.base ?? ''}`,
    `head=${result.head ?? ''}`,
  ].join('\n') + '\n';
}

function main(argv) {
  const opts = { root: process.cwd(), json: false };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    const key = { '--base': 'base', '--head': 'head', '--root': 'root', '--github-output': 'githubOutput' }[a];
    if (key && argv[i + 1] !== undefined) {
      opts[key] = a === '--root' ? path.resolve(argv[i + 1]) : argv[i + 1];
      i += 1;
    } else if (a === '--json') {
      opts.json = true;
    } else {
      console.error(`gate-route: unknown argument ${a}\nusage: gate-route.mjs [--base <rev>] [--head <rev>] [--root <dir>] [--json] [--github-output <file>]`);
      process.exit(2);
    }
  }
  const result = classify(opts);
  if (opts.githubOutput) fs.appendFileSync(opts.githubOutput, githubOutput(result));
  process.stdout.write(opts.json ? `${JSON.stringify({ ...result, steps: stepsOf(result) }, null, 2)}\n` : renderText(result));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
