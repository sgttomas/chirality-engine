// Finds the product dependencies the boundary check holds to DependsOn:
// Cargo path dependencies between workspace crates, Rust paths between
// Modules that share a crate and TypeScript imports and commands of an
// Interface (REQ-004), and the two TypeScript rules of packages/ui
// (REQ-005). Every location comes from the structure.

import path from 'node:path';
import { homesOf, interfacePaths, tokenMatches } from './product-structure.mjs';
import { findAnchoredPaths, findModuleReferences, stripRustCommentsAndStrings } from './rust-paths.mjs';
import { importSpecifiers, stringLiterals } from './js-imports.mjs';

const posix = path.posix;

function moduleHome(structure, file) {
  const homes = homesOf(structure, file);
  return homes.length === 1 && homes[0].module ? homes[0].module : null;
}

// Splits a TOML dotted key, keeping quoted parts whole.
function tomlKey(text) {
  const parts = [];
  let cur = '';
  let quote = null;
  for (const c of text) {
    if (quote) {
      if (c === quote) quote = null;
      else cur += c;
    } else if (c === '"' || c === "'") {
      quote = c;
    } else if (c === '.') {
      parts.push(cur.trim());
      cur = '';
    } else {
      cur += c;
    }
  }
  parts.push(cur.trim());
  return parts;
}

const DEP_TABLES = new Set(['dependencies', 'build-dependencies']);

function depSection(keys) {
  if (keys.length === 1 && DEP_TABLES.has(keys[0])) return { list: true };
  if (keys.length === 2 && keys[0] === 'workspace' && keys[1] === 'dependencies') return { list: true };
  if (keys.length === 3 && keys[0] === 'target' && DEP_TABLES.has(keys[2])) return { list: true };
  if (keys.length === 2 && DEP_TABLES.has(keys[0])) return { name: keys[1] };
  if (keys.length === 3 && keys[0] === 'workspace' && keys[1] === 'dependencies') return { name: keys[2] };
  if (keys.length === 4 && keys[0] === 'target' && DEP_TABLES.has(keys[2])) return { name: keys[3] };
  return null;
}

// Product dependency entries of a Cargo manifest: `{ name, path, workspace, line }`.
// Dev-dependencies build only tests and are not product dependencies.
export function cargoDependencies(text) {
  const deps = [];
  let section = null;
  let table = null;
  text.split('\n').forEach((raw, idx) => {
    const line = raw.replace(/\s#.*$|^#.*$/, '').trim();
    const header = /^\[\s*([^\][]+?)\s*\]$/.exec(line);
    if (header) {
      section = depSection(tomlKey(header[1]));
      table = section?.name ? { name: section.name, line: idx + 1 } : null;
      if (table) deps.push(table);
      return;
    }
    if (!section || !line.includes('=')) return;
    const eq = line.indexOf('=');
    const key = tomlKey(line.slice(0, eq));
    const value = line.slice(eq + 1).trim();
    const pathOf = (v) => /(?:^|[{,\s])path\s*=\s*["']([^"']+)["']/.exec(v)?.[1];
    const wsOf = (v) => /(?:^|[{,\s])workspace\s*=\s*true/.test(v);
    if (table) {
      if (key[0] === 'path') table.path = /^["']([^"']+)["']$/.exec(value)?.[1];
      if (key[0] === 'workspace' && value === 'true') table.workspace = true;
      return;
    }
    const entry = { name: key[0], line: idx + 1 };
    if (key.length === 2 && key[1] === 'path') entry.path = /^["']([^"']+)["']$/.exec(value)?.[1];
    else if (key.length === 2 && key[1] === 'workspace') entry.workspace = value === 'true';
    else {
      entry.path = pathOf(value);
      entry.workspace = wsOf(value);
    }
    deps.push(entry);
  });
  return deps;
}

// A crate directory as the workspace names it: `../engine/` is `engine`'s root.
function crateDir(p) {
  return posix.normalize(p).replace(/\/+$/, '') || '.';
}

export function crateDirs(files) {
  return files
    .filter((f) => posix.basename(f) === 'Cargo.toml')
    .map((f) => posix.dirname(f));
}

function crateOf(file, crates) {
  let best = null;
  for (const dir of crates) {
    if (dir === '.') continue;
    if (file.startsWith(`${dir}/`) && (!best || dir.length > best.length)) best = dir;
  }
  return best;
}

// REQ-004 Cargo: each path dependency between workspace crates is a
// dependency on every Module whose Locations lie in the target crate.
export function cargoEdges({ structure, files, read }) {
  const edges = [];
  const problems = [];
  const crates = crateDirs(files).filter((d) => d !== '.' && /\[package\]/.test(read(`${d}/Cargo.toml`) ?? ''));
  const rootManifest = read('Cargo.toml') ?? '';
  const workspacePaths = new Map();
  for (const d of cargoDependencies(rootManifest)) {
    if (d.path) workspacePaths.set(d.name, crateDir(d.path));
  }
  for (const crate of crates) {
    const manifest = `${crate}/Cargo.toml`;
    const from = moduleHome(structure, manifest);
    if (!from) continue;
    for (const dep of cargoDependencies(read(manifest) ?? '')) {
      let target = null;
      if (dep.path) target = crateDir(posix.join(crate, dep.path));
      else if (dep.workspace && workspacePaths.has(dep.name)) target = workspacePaths.get(dep.name);
      if (!target) continue;
      if (!crates.includes(target)) {
        problems.push({ rule: 'REQ-004', message: `${manifest}:${dep.line}: path dependency ${dep.name} names ${target}, which is not a tracked workspace crate` });
        continue;
      }
      const targets = new Set();
      for (const f of files) {
        if (!f.startsWith(`${target}/`)) continue;
        const home = moduleHome(structure, f);
        if (home && home !== from) targets.add(home);
      }
      for (const to of [...targets].sort()) {
        edges.push({ from, to, file: manifest, line: dep.line, by: `Cargo dependency ${dep.name} (${target})` });
      }
    }
  }
  return { edges, problems };
}

function rustModulePath(file, crate) {
  const rel = file.slice(crate.length + 1);
  if (!rel.startsWith('src/')) return null;
  const inner = rel.slice(4).replace(/\.rs$/, '');
  if (inner === 'lib' || inner === 'main') return [];
  const segs = inner.split('/');
  if (segs[segs.length - 1] === 'mod') segs.pop();
  return segs;
}

function rustPathOwner(segments, crate, fileSet, structure) {
  for (let n = segments.length; n >= 1; n -= 1) {
    const base = `${crate}/src/${segments.slice(0, n).join('/')}`;
    for (const candidate of [`${base}.rs`, `${base}/mod.rs`]) {
      if (fileSet.has(candidate)) return { found: true, module: moduleHome(structure, candidate) };
    }
  }
  for (const root of ['lib.rs', 'main.rs']) {
    if (fileSet.has(`${crate}/src/${root}`)) return { found: true, module: moduleHome(structure, `${crate}/src/${root}`) };
  }
  return { found: false, module: null };
}

// Rust module paths (from the crate root) of each Module's Locations inside
// `crate`'s src, e.g. a Module located at `crates/core/src/assignment` -> [['assignment']].
function moduleRustHeads(structure, crate) {
  const heads = new Map();
  for (const m of structure.modules) {
    for (const t of m.includes) {
      if (t.includes('*') || !t.startsWith(`${crate}/src/`)) continue;
      const segs = rustModulePath(t.endsWith('.rs') ? t : `${t}.rs`, crate);
      if (segs && segs.length > 0) {
        if (!heads.has(m.id)) heads.set(m.id, []);
        heads.get(m.id).push(segs);
      }
    }
  }
  return heads;
}

// REQ-004 Rust: paths between Modules that share a crate, read with comments
// and strings stripped; anchored paths are resolved to the file they name,
// and bare names of another Module's Rust module are read by
// `findModuleReferences`.
export function rustEdges({ structure, files, read }) {
  const edges = [];
  const fileSet = new Set(files);
  const crates = crateDirs(files).filter((d) => d !== '.');
  const headsByCrate = new Map();
  for (const file of files) {
    if (!file.endsWith('.rs')) continue;
    const from = moduleHome(structure, file);
    const crate = crateOf(file, crates);
    if (!from || !crate) continue;
    const modPath = rustModulePath(file, crate);
    if (modPath === null) continue;
    const text = read(file);
    if (text === null) continue;
    const code = stripRustCommentsAndStrings(text);
    const seen = new Set();
    const add = (to, line, by) => {
      const key = `${to}:${line}`;
      if (to === from || seen.has(key)) return;
      seen.add(key);
      edges.push({ from, to, file, line, by });
    };
    for (const ref of findAnchoredPaths(code, modPath)) {
      const owner = rustPathOwner(ref.segments, crate, fileSet, structure);
      if (owner.module) add(owner.module, ref.line, `Rust path ${ref.text}`);
    }
    if (!headsByCrate.has(crate)) headsByCrate.set(crate, moduleRustHeads(structure, crate));
    for (const [to, heads] of headsByCrate.get(crate)) {
      if (to === from) continue;
      for (const segs of heads) {
        for (const ref of findModuleReferences(code, segs)) {
          add(to, ref.line, ref.kind === 'imports' ? `Rust path ${ref.path}` : `Rust path (${ref.kind})`);
        }
      }
    }
  }
  return edges;
}

const JS_SOURCE = /\.(?:ts|tsx|mts|cts|js|jsx|mjs|cjs)$/;
const ENGINE_COMMAND = /(?:^|[^A-Za-z0-9_])engine:(?=[A-Za-z_$]|$)/;
const JS_EXTENSIONS = ['.ts', '.tsx', '.mts', '.cts', '.d.ts', '.js', '.jsx', '.mjs', '.cjs'];

// The tracked file a relative specifier names, trying the extensions and
// index files TypeScript resolves; otherwise the joined path itself.
function resolveRelative(file, specifier, fileSet) {
  const target = posix.normalize(posix.join(posix.dirname(file), specifier));
  const stem = target.replace(/\.[cm]?js$/, '');
  const candidates = [target, ...JS_EXTENSIONS.map((e) => `${stem}${e}`), ...JS_EXTENSIONS.map((e) => `${target}/index${e}`)];
  return candidates.find((c) => fileSet.has(c)) ?? target;
}

// REQ-004 TypeScript: an import of a file an Interface names, or a named
// `engine:` command (the Interface naming the command list), is a dependency
// on that Interface's provider.
export function typescriptEdges({ structure, files, read }) {
  const edges = [];
  const fileSet = new Set(files);
  const named = interfacePaths(structure);
  const provider = new Map(structure.interfaces.map((f) => [f.id, f.provider]));
  const commandList = named.find((p) => p.token === REQ005_PATHS.commands);
  for (const file of files) {
    if (!JS_SOURCE.test(file)) continue;
    const from = moduleHome(structure, file);
    const text = from ? read(file) : null;
    if (text === null) continue;
    const seen = new Set();
    const add = (iface, line, by) => {
      const to = provider.get(iface);
      if (!to || to === from || seen.has(`${to}:${line}`)) return;
      seen.add(`${to}:${line}`);
      edges.push({ from, to, file, line, by });
    };
    for (const { specifier, line } of importSpecifiers(text)) {
      if (!specifier.startsWith('.')) continue;
      const target = resolveRelative(file, specifier, fileSet);
      for (const p of named) {
        if (tokenMatches(p.token, target)) add(p.interface, line, `import "${specifier}" of ${p.interface} ${p.role} \`${p.token}\``);
      }
    }
    if (!commandList) continue;
    for (const { value, line } of stringLiterals(text)) {
      if (ENGINE_COMMAND.test(value)) add(commandList.interface, line, `${commandList.interface} command "${value}"`);
    }
  }
  return edges;
}

// The paths REQ-005 names. Each must be named by the Interface Register, so
// the rule cannot drift from the structure without failing.
export const REQ005_PATHS = {
  bindings: 'packages/ui/src/engine/bindings',
  barrel: 'packages/ui/src/engine/types.ts',
  commands: 'packages/ui/src/engine/commands.ts',
};

// REQ-005: within the package holding the bindings barrel, only the barrel
// imports the generated bindings from outside them, and only the command
// list names an `engine:` command.
export function typescriptProblems({ structure, files, read }) {
  const problems = [];
  const named = new Set(interfacePaths(structure).map((p) => p.token));
  for (const [role, p] of Object.entries(REQ005_PATHS)) {
    if (!named.has(p)) problems.push({ rule: 'REQ-005', message: `${p} (${role}) is not named by any Interface in the structure` });
  }
  let pkg = posix.dirname(REQ005_PATHS.barrel);
  while (pkg !== '.' && !files.includes(`${pkg}/package.json`)) pkg = posix.dirname(pkg);
  if (pkg === '.') {
    problems.push({ rule: 'REQ-005', message: `no tracked package.json holds ${REQ005_PATHS.barrel}` });
    return problems;
  }
  const { bindings, barrel, commands } = REQ005_PATHS;
  for (const file of files) {
    if (!file.startsWith(`${pkg}/`) || !JS_SOURCE.test(file)) continue;
    if (tokenMatches(bindings, file)) continue;
    const text = read(file);
    if (text === null) continue;
    if (file !== barrel) {
      for (const { specifier, line } of importSpecifiers(text)) {
        const hit = specifier.startsWith('.')
          ? tokenMatches(bindings, posix.normalize(posix.join(posix.dirname(file), specifier)))
          : /(?:^|\/)engine\/bindings(?:\/|$)/.test(specifier);
        if (hit) problems.push({ rule: 'REQ-005', message: `${file}:${line}: imports the generated bindings ("${specifier}"); only ${barrel} may` });
      }
    }
    if (file !== commands) {
      for (const { value, line } of stringLiterals(text)) {
        if (ENGINE_COMMAND.test(value)) problems.push({ rule: 'REQ-005', message: `${file}:${line}: names an engine: command ("${value}"); only ${commands} may` });
      }
    }
  }
  return problems;
}
