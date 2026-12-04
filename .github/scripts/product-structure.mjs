// Reads execution/PRODUCT_STRUCTURE.md as its "Reading the tables" section
// defines it. The one parser for the boundary check, the PR router and the
// gate that runs them; no Module boundary is written anywhere else.

export const STRUCTURE_PATH = 'execution/PRODUCT_STRUCTURE.md';
export const TOP_LEVEL_FILES = '(top-level files)';

const SECTIONS = {
  modules: { heading: '### Modules, in dependency order', columns: ['ModuleID', 'DependsOn', 'HighConsequence', 'Locations'] },
  outside: { heading: '### Outside the product partition', columns: ['Root'] },
  departures: { heading: '### Recorded departures from dependency order', columns: ['From', 'To', 'Path'] },
  interfaces: { heading: '## 2. Interface Register', columns: ['InterfaceID', 'ProviderModuleID', 'DefinedBy', 'Notes'] },
};

const MODULE_ID = /^MOD-\d{2}$/;
const INTERFACE_ID = /^IF-\d{2}$/;
const ROUTED_WITH = 'Routed with:';

function problem(rule, message) {
  return { rule, message };
}

// Splits a Markdown table row into trimmed cells; `|` inside backticks or
// escaped as `\|` stays in its cell. Returns null when the line is not a row.
export function splitRow(line) {
  const text = line.trim();
  if (!text.startsWith('|') || !text.endsWith('|') || text.length < 2) return null;
  const cells = [];
  let cell = '';
  let inCode = false;
  for (let i = 1; i < text.length; i += 1) {
    const c = text[i];
    if (c === '\\' && text[i + 1] === '|') {
      cell += '|';
      i += 1;
    } else if (c === '`') {
      inCode = !inCode;
      cell += c;
    } else if (c === '|' && !inCode) {
      cells.push(cell.trim());
      cell = '';
    } else {
      cell += c;
    }
  }
  if (inCode || cell.trim() !== '') return null;
  return cells;
}

function readTable(lines, section, problems) {
  const start = lines.findIndex((l) => l.trim() === section.heading);
  if (start === -1) {
    problems.push(problem('REQ-001', `section "${section.heading}" not found`));
    return [];
  }
  let i = start + 1;
  while (i < lines.length && !lines[i].trim().startsWith('|') && !lines[i].startsWith('#')) i += 1;
  if (i >= lines.length || !lines[i].trim().startsWith('|')) {
    problems.push(problem('REQ-001', `section "${section.heading}" has no table`));
    return [];
  }
  const header = splitRow(lines[i]);
  const separator = splitRow(lines[i + 1] ?? '');
  if (!header || !separator || separator.length !== header.length || !separator.every((c) => /^:?-{3,}:?$/.test(c))) {
    problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${i + 1}: malformed table header under "${section.heading}"`));
    return [];
  }
  const missing = section.columns.filter((c) => !header.includes(c));
  if (missing.length > 0) {
    problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${i + 1}: table under "${section.heading}" lacks column ${missing.join(', ')}`));
    return [];
  }
  const rows = [];
  let j = i + 2;
  for (; j < lines.length && lines[j].trim().startsWith('|'); j += 1) {
    const cells = splitRow(lines[j]);
    if (!cells || cells.length !== header.length) {
      problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${j + 1}: malformed row (expected ${header.length} cells, found ${cells ? cells.length : 'an unterminated row'})`));
      continue;
    }
    const row = { line: j + 1 };
    header.forEach((name, k) => {
      row[name] = cells[k];
    });
    rows.push(row);
  }
  if (j < lines.length && lines[j].trim() !== '') {
    problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${j + 1}: table under "${section.heading}" continues with a line that is not a row (a table ends at a blank line)`));
  }
  return rows;
}

function validToken(token) {
  return token !== '' && !token.startsWith('/') && !token.endsWith('/') && !token.split('/').some((s) => s === '' || s === '.' || s === '..');
}

// Parses a cell that is `-` or only space-separated backticked path tokens.
function tokenList(cell, where, problems, { allowDash }) {
  if (allowDash && cell === '-') return [];
  if (!/^(`[^`]+`\s*)+$/.test(cell)) {
    problems.push(problem('REQ-001', `${where}: expected space-separated path tokens${allowDash ? ' or -' : ''}, found "${cell}"`));
    return [];
  }
  const tokens = [...cell.matchAll(/`([^`]+)`/g)].map((m) => m[1]);
  for (const t of tokens) {
    const bare = t.startsWith('!') ? t.slice(1) : t;
    if (!validToken(bare)) problems.push(problem('REQ-001', `${where}: "${t}" is not a repository-relative path token`));
  }
  return tokens;
}

function singleToken(cell, where, problems) {
  const m = /^`([^`]+)`$/.exec(cell);
  if (!m || !validToken(m[1]) || m[1].includes('*')) {
    problems.push(problem('REQ-001', `${where}: expected one path token naming a file, found "${cell}"`));
    return null;
  }
  return m[1];
}

function moduleId(text, where, problems) {
  if (!MODULE_ID.test(text)) {
    problems.push(problem('REQ-001', `${where}: "${text}" is not a MOD-NN`));
    return null;
  }
  return text;
}

function parseModules(rows, problems) {
  return rows.map((row) => {
    const where = `${STRUCTURE_PATH}:${row.line}`;
    const id = moduleId(row.ModuleID, `${where} ModuleID`, problems);
    let dependsOn = [];
    if (row.DependsOn !== '-') {
      if (!/^MOD-\d{2}(\s*,\s*MOD-\d{2})*$/.test(row.DependsOn)) {
        problems.push(problem('REQ-001', `${where} DependsOn: expected comma-separated MOD-NN or -, found "${row.DependsOn}"`));
      } else {
        dependsOn = row.DependsOn.split(',').map((s) => s.trim());
      }
    }
    if (row.HighConsequence !== 'yes' && row.HighConsequence !== 'no') {
      problems.push(problem('REQ-001', `${where} HighConsequence: expected yes or no, found "${row.HighConsequence}"`));
    }
    const tokens = tokenList(row.Locations, `${where} Locations`, problems, { allowDash: true });
    return {
      id,
      name: row.Name ?? '',
      line: row.line,
      dependsOn,
      highConsequence: row.HighConsequence === 'yes',
      includes: tokens.filter((t) => !t.startsWith('!')),
      excludes: tokens.filter((t) => t.startsWith('!')).map((t) => t.slice(1)),
    };
  });
}

function parseOutside(rows, problems) {
  return rows.map((row) => {
    const where = `${STRUCTURE_PATH}:${row.line} Root`;
    if (row.Root === TOP_LEVEL_FILES) return { root: TOP_LEVEL_FILES, line: row.line };
    const tokens = tokenList(row.Root, where, problems, { allowDash: false });
    if (tokens.length > 1) problems.push(problem('REQ-001', `${where}: expected one path token, found ${tokens.length}`));
    if (tokens.some((t) => t.startsWith('!'))) problems.push(problem('REQ-001', `${where}: an outside root cannot be an exclusion`));
    return { root: tokens[0] ?? null, line: row.line };
  }).filter((o) => o.root !== null);
}

function parseDepartures(rows, problems) {
  return rows.map((row) => {
    const where = `${STRUCTURE_PATH}:${row.line}`;
    return {
      from: moduleId(row.From, `${where} From`, problems),
      to: moduleId(row.To, `${where} To`, problems),
      path: singleToken(row.Path, `${where} Path`, problems),
      line: row.line,
    };
  });
}

function parseInterfaces(rows, problems) {
  return rows.map((row) => {
    const where = `${STRUCTURE_PATH}:${row.line}`;
    if (!INTERFACE_ID.test(row.InterfaceID)) problems.push(problem('REQ-001', `${where} InterfaceID: "${row.InterfaceID}" is not an IF-NN`));
    const provider = moduleId(row.ProviderModuleID, `${where} ProviderModuleID`, problems);
    const d = /^`([^`]+)`/.exec(row.DefinedBy);
    const count = (row.DefinedBy.match(/`[^`]*`/g) ?? []).length;
    let definedBy = null;
    if (!d || count !== 1) {
      problems.push(problem('REQ-001', `${where} DefinedBy: expected exactly one backticked token, first, found "${row.DefinedBy}"`));
    } else if (d[1].startsWith('external:')) {
      if (!/^external:[a-z0-9][a-z0-9.-]*$/.test(d[1])) problems.push(problem('REQ-001', `${where} DefinedBy: malformed external definer "${d[1]}"`));
      definedBy = { external: d[1] };
    } else if (!validToken(d[1]) || d[1].includes('*')) {
      problems.push(problem('REQ-001', `${where} DefinedBy: "${d[1]}" is neither a path token without * nor external:<name>`));
    } else {
      definedBy = { path: d[1] };
    }
    let routedWith = [];
    const at = row.Notes.indexOf(ROUTED_WITH);
    if (at !== -1) {
      routedWith = tokenList(row.Notes.slice(at + ROUTED_WITH.length).trim(), `${where} Routed with`, problems, { allowDash: false });
    }
    return { id: row.InterfaceID, provider, definedBy, routedWith, line: row.line };
  });
}

function checkIds(structure, problems) {
  const seen = new Set();
  for (const m of structure.modules) {
    if (m.id && seen.has(m.id)) problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${m.line}: duplicate Module ${m.id}`));
    if (m.id) seen.add(m.id);
  }
  const ifSeen = new Set();
  for (const f of structure.interfaces) {
    if (ifSeen.has(f.id)) problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${f.line}: duplicate Interface ${f.id}`));
    ifSeen.add(f.id);
  }
  const known = (id, where) => {
    if (id && !seen.has(id)) problems.push(problem('REQ-001', `${where}: unknown Module ${id}`));
  };
  for (const m of structure.modules) {
    for (const dep of m.dependsOn) known(dep, `${STRUCTURE_PATH}:${m.line} DependsOn`);
  }
  for (const d of structure.departures) {
    known(d.from, `${STRUCTURE_PATH}:${d.line} From`);
    known(d.to, `${STRUCTURE_PATH}:${d.line} To`);
  }
  for (const f of structure.interfaces) known(f.provider, `${STRUCTURE_PATH}:${f.line} ProviderModuleID`);
}

// Parses the structure text. `problems` names every table the reader could
// not take as written; what did parse is still returned.
export function parseStructure(text) {
  const lines = text.split('\n');
  const problems = [];
  const structure = {
    modules: parseModules(readTable(lines, SECTIONS.modules, problems), problems),
    outside: parseOutside(readTable(lines, SECTIONS.outside, problems), problems),
    departures: parseDepartures(readTable(lines, SECTIONS.departures, problems), problems),
    interfaces: parseInterfaces(readTable(lines, SECTIONS.interfaces, problems), problems),
  };
  checkIds(structure, problems);
  return { structure, problems };
}

const globCache = new Map();

function globRegex(token) {
  let re = globCache.get(token);
  if (!re) {
    let src = '';
    for (let i = 0; i < token.length; i += 1) {
      if (token.startsWith('**/', i)) {
        src += '(?:[^/]+/)*';
        i += 2;
      } else if (token[i] === '*') {
        src += '[^/]*';
      } else {
        src += token[i].replace(/[.+?^${}()|[\]\\]/g, '\\$&');
      }
    }
    re = new RegExp(`^${src}$`);
    globCache.set(token, re);
  }
  return re;
}

// Whether path token `token` (or `(top-level files)`) matches `file`.
export function tokenMatches(token, file) {
  if (token === TOP_LEVEL_FILES) return !file.includes('/');
  if (token.includes('*')) return globRegex(token).test(file);
  return file === token || file.startsWith(`${token}/`);
}

export function moduleMatches(module, file) {
  return module.includes.some((t) => tokenMatches(t, file)) && !module.excludes.some((t) => tokenMatches(t, file));
}

// Every home `file` has: `{ module }` for each Module and `{ outside }` for
// each outside root that matches it. One home is the rule; this reports all.
export function homesOf(structure, file) {
  const homes = [];
  for (const m of structure.modules) {
    if (m.id && moduleMatches(m, file)) homes.push({ module: m.id });
  }
  for (const o of structure.outside) {
    if (tokenMatches(o.root, file)) homes.push({ outside: o.root });
  }
  return homes;
}

export function homeLabel(home) {
  return home.module ?? `outside root ${home.outside}`;
}

// REQ-001 path resolution: every path token the structure names matches at
// least one tracked file (`external:` definers name none and are exempt).
export function unmatchedTokens(structure, files) {
  const problems = [];
  const matchesAny = (token) => files.some((f) => tokenMatches(token, f));
  const check = (token, where) => {
    if (!matchesAny(token)) problems.push(problem('REQ-001', `${where}: path token \`${token}\` matches no tracked file`));
  };
  for (const m of structure.modules) {
    const where = `${STRUCTURE_PATH}:${m.line} ${m.id} Locations`;
    for (const t of m.includes) check(t, where);
    for (const t of m.excludes) check(t, `${where} (exclusion)`);
  }
  for (const o of structure.outside) {
    if (o.root !== TOP_LEVEL_FILES) check(o.root, `${STRUCTURE_PATH}:${o.line} outside Root`);
  }
  for (const d of structure.departures) {
    if (d.path && !files.includes(d.path)) {
      problems.push(problem('REQ-001', `${STRUCTURE_PATH}:${d.line} departure Path: \`${d.path}\` is not a tracked file`));
    }
  }
  for (const f of structure.interfaces) {
    if (f.definedBy?.path) check(f.definedBy.path, `${STRUCTURE_PATH}:${f.line} ${f.id} DefinedBy`);
    for (const t of f.routedWith) check(t, `${STRUCTURE_PATH}:${f.line} ${f.id} Routed with`);
  }
  return problems;
}

// Every repository path an Interface names, as `{ token, interface, role }`.
export function interfacePaths(structure) {
  const out = [];
  for (const f of structure.interfaces) {
    if (f.definedBy?.path) out.push({ token: f.definedBy.path, interface: f.id, role: 'DefinedBy' });
    for (const t of f.routedWith) out.push({ token: t, interface: f.id, role: 'Routed with' });
  }
  return out;
}
