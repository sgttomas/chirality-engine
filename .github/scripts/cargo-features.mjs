// The features Cargo builds each package with when a set of workspace
// packages is tested together, as its resolver reports them (`cargo tree`,
// with development dependencies, for the host). Two test selections build a
// workspace crate's code alike only when it has the same features in both.

import { spawnSync } from 'node:child_process';

// `cargo tree` output in `{p}|{f}` form: `Map<package, [features]>`, a
// package built twice (for the host and the target) listing both, sorted.
export function parseFeatureSets(text) {
  const sets = new Map();
  for (const line of text.split('\n')) {
    const at = line.lastIndexOf('|');
    if (at === -1) continue;
    const pkg = line.slice(0, at).trim();
    const features = line.slice(at + 1).replace(/\s*\(\*\)\s*$/, '').split(',').map((f) => f.trim()).filter(Boolean).sort().join(',');
    if (!sets.has(pkg)) sets.set(pkg, new Set());
    sets.get(pkg).add(features);
  }
  return new Map([...sets].map(([pkg, s]) => [pkg, [...s].sort()]));
}

// The features each package builds with when `packages` are tested together.
export function featureSets(root, packages) {
  const args = ['tree', '--locked', '-e', 'normal,build,dev', '--prefix', 'none', '-f', '{p}|{f}', ...packages.flatMap((p) => ['-p', p])];
  const r = spawnSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (r.status !== 0) throw new Error(`cargo tree exited ${r.status ?? r.signal}: ${(r.stderr ?? '').trim()}`);
  return parseFeatureSets(r.stdout);
}

// The packages named in `names` that `part` builds with features other than
// `whole` gives them.
export function featureDifferences(part, whole, names) {
  return [...part]
    .filter(([pkg, sets]) => names.has(pkg.split(' ')[0]) && JSON.stringify(whole.get(pkg)) !== JSON.stringify(sets))
    .map(([pkg]) => pkg.split(' ')[0]);
}
