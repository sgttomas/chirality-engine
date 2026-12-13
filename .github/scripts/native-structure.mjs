// One build package per local Module. Cargo supplies the workspace and its
// edges. The UI ships the files npm packs. Only the Module table sets policy.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { git } from './git-diff.mjs';
import { STRUCTURE_PATH, parseStructure } from './product-structure.mjs';

function output(cwd, command, args) {
  return JSON.parse(execFileSync(command, args, { cwd, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] }));
}

// Run the build tools on the requested revision, including deleted files at
// the merge base. The working tree and its untracked files cannot supply it.
export function atRevision(root, rev, visit) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'engine-structure-'));
  try {
    const input = git(root, ['archive', '--format=tar', rev], { encoding: 'buffer' });
    execFileSync('tar', ['-xf', '-'], { cwd: dir, input });
    return visit(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

export function cargoCrates(root) {
  const metadata = output(root, 'cargo', ['metadata', '--format-version', '1', '--locked', '--offline', '--no-deps']);
  const relative = (file) => path.relative(metadata.workspace_root, file).split(path.sep).join('/');
  const members = new Map(metadata.packages.map((p) => [p.id, p]));
  return metadata.workspace_members.map((id) => {
    const p = members.get(id);
    const dir = path.posix.dirname(relative(p.manifest_path));
    const edges = p.dependencies.filter((d) => d.path).map((d) => ({ dir: relative(d.path), kind: d.kind }));
    const targets = p.targets.filter((t) => !t.kind.some((k) => ['test', 'bench', 'example'].includes(k)))
      .map((t) => ({ source: relative(t.src_path), edition: t.edition }));
    return { kind: 'crate', name: p.name, dir, edges, targets, features: Object.keys(p.features) };
  });
}

function npmPackages(root, files) {
  return files.filter((f) => path.posix.basename(f) === 'package.json').map((manifest) => {
    const dir = path.posix.dirname(manifest);
    const [pack] = output(path.join(root, dir), 'npm', ['pack', '--dry-run', '--json', '--ignore-scripts', '--offline']);
    return { kind: 'npm', name: pack.name, dir, packed: new Set(pack.files.map((f) => path.posix.join(dir, f.path))) };
  });
}

// Keep diagnostics independent of temporary directory and local install paths.
export function bindPackages(structure, root, files) {
  const problems = [];
  const seen = new Set();
  const packages = [...cargoCrates(root), ...npmPackages(root, files)];
  for (const m of structure.modules) {
    if (!m.package) continue;
    const found = packages.filter((p) => p.name === m.package);
    if (found.length !== 1 || seen.has(m.package)) {
      problems.push({ rule: 'REQ-001', message: `${STRUCTURE_PATH}:${m.line} ${m.id}: expected one unclaimed build package ${m.package}` });
      continue;
    }
    m.build = found[0];
    seen.add(m.package);
  }
  for (const p of packages) {
    if (!seen.has(p.name)) problems.push({ rule: 'REQ-001', message: `no Module claims ${p.name} (${p.dir})` });
  }
  return problems;
}

export function crateOrderProblems(structure) {
  const byDir = new Map(structure.modules.filter((m) => m.build?.kind === 'crate').map((m) => [m.build.dir, m]));
  const problems = [];
  for (const m of byDir.values()) {
    for (const edge of m.build.edges) {
      if (edge.kind === 'dev') continue;
      const to = byDir.get(edge.dir);
      if (!to || !m.dependsOn.includes(to.id)) {
        const target = to ? `${to.id} (${to.package})` : `undeclared crate at ${edge.dir}`;
        problems.push({ rule: 'REQ-004', message: `${m.build.dir}/Cargo.toml: ${m.id} (${m.package}) -> ${target} by ${edge.kind ?? 'normal'} dependency outside DependsOn` });
      }
    }
  }
  return problems;
}

function boundStructure(dir, rev, files) {
  const { structure, problems } = parseStructure(fs.readFileSync(path.join(dir, STRUCTURE_PATH), 'utf8'));
  if (!problems.length) problems.push(...bindPackages(structure, dir, files));
  if (problems.length) throw new Error(`${STRUCTURE_PATH} at ${rev}: ${problems[0].message}`);
  return structure;
}

export function structureAt(root, rev, visit = (s) => s, { optional = false } = {}) {
  return atRevision(root, rev, (dir) => {
    const files = git(root, ['ls-tree', '-r', '--name-only', '-z', rev]).split('\0');
    let structure;
    try {
      structure = boundStructure(dir, rev, files);
    } catch (error) {
      if (optional) return null;
      throw error;
    }
    return visit(structure, dir);
  });
}
