#!/usr/bin/env node
// Boundary check (Node 24, zero dependencies): holds the tracked files to the
// Modules, outside roots, dependency order and recorded departures written
// in execution/PRODUCT_STRUCTURE.md.
//
//   node .github/scripts/boundary-check.mjs [--root <dir>]

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  STRUCTURE_PATH,
  homeLabel,
  homesOf,
  parseStructure,
  unmatchedTokens,
} from './product-structure.mjs';
import { cargoEdges, rustEdges, typescriptEdges, typescriptProblems } from './dependency-rules.mjs';

export function trackedFiles(root) {
  return execFileSync('git', ['-c', 'core.quotePath=false', 'ls-files', '-z'], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
    .split('\0')
    .filter(Boolean)
    .sort();
}

function reader(root) {
  return (file) => {
    const full = path.join(root, file);
    try {
      if (!fs.lstatSync(full).isFile()) return null;
      return fs.readFileSync(full, 'utf8');
    } catch {
      return null;
    }
  };
}

// REQ-002: one home per tracked file, and every exclusion set somewhere.
export function partitionProblems(structure, files) {
  const problems = [];
  for (const file of files) {
    const homes = homesOf(structure, file);
    if (homes.length === 0) {
      problems.push({ rule: 'REQ-002', message: `${file}: no home (matches no Module and no outside root)` });
    } else if (homes.length > 1) {
      problems.push({ rule: 'REQ-002', message: `${file}: ${homes.length} homes (${homes.map(homeLabel).join(', ')})` });
    }
  }
  const roots = new Set(structure.outside.map((o) => o.root));
  for (const m of structure.modules) {
    for (const ex of m.excludes) {
      const elsewhere = roots.has(ex) || structure.modules.some((o) => o !== m && o.includes.includes(ex));
      if (!elsewhere) {
        problems.push({ rule: 'REQ-002', message: `${STRUCTURE_PATH}:${m.line} ${m.id} exclusion \`!${ex}\` is neither an outside root nor another Module's included token` });
      }
    }
  }
  return problems;
}

// REQ-003: DependsOn is acyclic and each Module is listed after its dependencies.
export function orderProblems(structure) {
  const problems = [];
  const byId = new Map(structure.modules.filter((m) => m.id).map((m) => [m.id, m]));
  const state = new Map();
  const reported = new Set();
  const visit = (id, stack) => {
    if (state.get(id) === 'done') return;
    if (state.get(id) === 'open') {
      const cycle = [...stack.slice(stack.indexOf(id)), id];
      const key = [...new Set(cycle)].sort().join(',');
      if (!reported.has(key)) {
        reported.add(key);
        problems.push({ rule: 'REQ-003', message: `DependsOn cycle: ${cycle.join(' -> ')}` });
      }
      return;
    }
    state.set(id, 'open');
    for (const dep of byId.get(id).dependsOn) {
      if (byId.has(dep)) visit(dep, [...stack, id]);
    }
    state.set(id, 'done');
  };
  for (const id of byId.keys()) visit(id, []);
  const index = new Map(structure.modules.map((m, i) => [m.id, i]));
  for (const m of structure.modules) {
    for (const dep of m.dependsOn) {
      if (index.has(dep) && index.get(dep) >= index.get(m.id)) {
        problems.push({ rule: 'REQ-003', message: `${STRUCTURE_PATH}:${m.line} ${m.id} is listed before ${dep}, which it depends on` });
      }
    }
  }
  return problems;
}

// REQ-004: each product dependency is in DependsOn, or is excused by a
// recorded departure at exactly its file. Returns problems and the
// departures that excused something.
export function dependencyProblems(structure, edges) {
  const problems = [];
  const deps = new Map(structure.modules.map((m) => [m.id, new Set(m.dependsOn)]));
  const used = new Map();
  for (const e of edges) {
    if (deps.get(e.from)?.has(e.to)) continue;
    const departure = structure.departures.find((d) => d.from === e.from && d.to === e.to && d.path === e.file);
    if (departure) {
      used.set(departure, (used.get(departure) ?? 0) + 1);
      continue;
    }
    problems.push({ rule: 'REQ-004', message: `${e.file}:${e.line}: ${e.from} -> ${e.to} by ${e.by}, but ${e.to} is not in ${e.from} DependsOn and no departure records it here` });
  }
  for (const d of structure.departures) {
    if (!used.has(d)) {
      problems.push({ rule: 'REQ-004', message: `${STRUCTURE_PATH}:${d.line} departure ${d.from} -> ${d.to} at \`${d.path}\` excuses no dependency` });
    }
  }
  return { problems, used };
}

export function runBoundaryCheck(root = process.cwd()) {
  const files = trackedFiles(root);
  const read = reader(root);
  const text = read(STRUCTURE_PATH);
  if (text === null) {
    return { ok: false, problems: [{ rule: 'REQ-001', message: `${STRUCTURE_PATH} is not a tracked file` }] };
  }
  const { structure, problems } = parseStructure(text);
  problems.push(...unmatchedTokens(structure, files));
  problems.push(...partitionProblems(structure, files));
  problems.push(...orderProblems(structure));
  const cargo = cargoEdges({ structure, files, read });
  problems.push(...cargo.problems);
  const deps = dependencyProblems(structure, [...cargo.edges, ...rustEdges({ structure, files, read }), ...typescriptEdges({ structure, files, read })]);
  problems.push(...deps.problems);
  problems.push(...typescriptProblems({ structure, files, read }));
  const departures = [...deps.used.keys()].map((d) => `${d.path} (${d.from} -> ${d.to}, ${deps.used.get(d)} references)`);
  return {
    ok: problems.length === 0,
    problems,
    files: files.length,
    modules: structure.modules.length,
    outside: structure.outside.length,
    departures,
  };
}

function main(argv) {
  let root = process.cwd();
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--root' && argv[i + 1]) {
      root = path.resolve(argv[i + 1]);
      i += 1;
    } else {
      console.error(`boundary-check: unknown argument ${argv[i]}\nusage: boundary-check.mjs [--root <dir>]`);
      process.exit(2);
    }
  }
  const result = runBoundaryCheck(root);
  if (!result.ok) {
    console.error('boundary-check failed:');
    for (const p of result.problems) console.error(`  - ${p.rule}: ${p.message}`);
    process.exit(1);
  }
  const excused = result.departures.length === 0 ? 'no departures applied' : `${result.departures.length} departure applied: ${result.departures.join('; ')}`;
  console.log(`boundary-check: ok (${result.files} tracked files, ${result.modules} Modules, ${result.outside} outside roots, ${excused})`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2));
}
