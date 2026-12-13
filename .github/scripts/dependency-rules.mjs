// TypeScript imports, generated bindings and IPC calls across Interfaces.

import path from 'node:path';
import { homesOf, interfacePaths, tokenMatches } from './product-structure.mjs';
import { importSpecifiers, stringLiterals } from './js-imports.mjs';

const posix = path.posix;

function moduleHome(structure, file) {
  const homes = homesOf(structure, file);
  return homes.length === 1 && homes[0].module ? homes[0].module : null;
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
