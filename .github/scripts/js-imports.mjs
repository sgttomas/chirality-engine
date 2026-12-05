// Reads TypeScript/JavaScript source for the boundary check: the module
// specifiers it imports and the string literals it names, with comments,
// regular expressions and template text kept out of the import search.

const REGEX_PRECEDERS = new Set('(,=:[!&|?{};+-*%<>~^'.split(''));
const REGEX_KEYWORDS = new Set([
  'return', 'typeof', 'instanceof', 'case', 'do', 'else', 'in', 'of', 'new',
  'delete', 'void', 'throw', 'yield', 'await',
]);

function regexAllowed(out) {
  let k = out.length - 1;
  while (k >= 0 && /\s/.test(out[k])) k -= 1;
  if (k < 0) return true;
  if (REGEX_PRECEDERS.has(out[k])) return true;
  const word = /([A-Za-z_$][A-Za-z0-9_$]*)$/.exec(out.slice(0, k + 1));
  return Boolean(word && REGEX_KEYWORDS.has(word[1]));
}

// A slash in JSX markup: a closing tag (`</a>`, `</>`) or the end of a
// self-closing tag after an expression attribute (`<A x={a}/>`).
function jsxSlash(source, i, out) {
  return out.endsWith('<') || (source[i + 1] === '>' && out.trimEnd().endsWith('}'));
}

// The end (after any flags) of the regular expression literal opening at
// `i`, or -1 when no unescaped `/` closes it on the same line.
function regexEnd(source, i) {
  let j = i + 1;
  let inClass = false;
  while (j < source.length && source[j] !== '\n') {
    if (source[j] === '\\') {
      if (source[j + 1] === '\n' || j + 1 >= source.length) return -1;
      j += 2;
      continue;
    }
    if (source[j] === '[') inClass = true;
    else if (source[j] === ']') inClass = false;
    else if (source[j] === '/' && !inClass) {
      j += 1;
      while (j < source.length && /[a-z]/.test(source[j])) j += 1;
      return j;
    }
    j += 1;
  }
  return -1;
}

function blank(text) {
  return text.replace(/[^\n]/g, ' ');
}

// Returns `code` (comments and regular expressions blanked, each string
// literal replaced by `"#<n>"`) and `strings` (each literal's text and line).
// `onComment(start, end)`, when given, receives each comment's span.
export function lexJs(source, onComment) {
  let out = '';
  const strings = [];
  let line = 1;
  let i = 0;
  const push = (value, startLine) => {
    out += `"#${strings.length}"`;
    strings.push({ value, line: startLine });
  };
  while (i < source.length) {
    const c = source[i];
    if (c === '\n') {
      line += 1;
      out += c;
      i += 1;
      continue;
    }
    if (c === '/' && source[i + 1] === '/') {
      const start = i;
      while (i < source.length && source[i] !== '\n') i += 1;
      onComment?.(start, i);
      continue;
    }
    if (c === '/' && source[i + 1] === '*') {
      const end = source.indexOf('*/', i + 2);
      const stop = end === -1 ? source.length : end + 2;
      const body = source.slice(i, stop);
      onComment?.(i, stop);
      out += blank(body);
      line += (body.match(/\n/g) || []).length;
      i = stop;
      continue;
    }
    if (c === '"' || c === "'") {
      let j = i + 1;
      let value = '';
      let breaks = 0;
      while (j < source.length && source[j] !== c && source[j] !== '\n') {
        if (source[j] === '\\' && j + 1 < source.length) {
          if (source[j + 1] === '\n') breaks += 1;
          else value += source[j + 1];
          j += 2;
          continue;
        }
        value += source[j];
        j += 1;
      }
      push(value, line);
      out += '\n'.repeat(breaks);
      line += breaks;
      i = source[j] === c ? j + 1 : j;
      continue;
    }
    if (c === '`') {
      let j = i + 1;
      let depth = 0;
      while (j < source.length) {
        if (source[j] === '\\') {
          j += 2;
          continue;
        }
        if (depth === 0 && source[j] === '`') break;
        if (source[j] === '$' && source[j + 1] === '{') {
          depth += 1;
          j += 2;
          continue;
        }
        if (depth > 0 && source[j] === '}') depth -= 1;
        j += 1;
      }
      const raw = source.slice(i + 1, j);
      push(raw, line);
      const lines = (raw.match(/\n/g) || []).length;
      out += '\n'.repeat(lines);
      line += lines;
      i = j + 1;
      continue;
    }
    if (c === '/' && !jsxSlash(source, i, out) && regexAllowed(out)) {
      const end = regexEnd(source, i);
      if (end !== -1) {
        out += blank(source.slice(i, end));
        i = end;
        continue;
      }
    }
    out += c;
    i += 1;
  }
  return { code: out, strings };
}

const SPECIFIER_PATTERNS = [
  /(?<![A-Za-z0-9_$.])(?:import|export)\b[^;"]*?\bfrom\s*"#(\d+)"/g,
  /(?<![A-Za-z0-9_$.])import\s*"#(\d+)"/g,
  /(?<![A-Za-z0-9_$.])import\s*\(\s*"#(\d+)"/g,
  /(?<![A-Za-z0-9_$.])require\s*\(\s*"#(\d+)"/g,
];

// Every module specifier `source` imports, re-exports, imports dynamically
// or requires, with its line.
export function importSpecifiers(source) {
  const { code, strings } = lexJs(source);
  const found = new Map();
  for (const re of SPECIFIER_PATTERNS) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(code)) !== null) {
      const s = strings[Number(m[1])];
      found.set(Number(m[1]), { specifier: s.value, line: s.line });
    }
  }
  return [...found.entries()].sort((a, b) => a[0] - b[0]).map(([, v]) => v);
}

// Every string literal (template text included) in `source`.
export function stringLiterals(source) {
  return lexJs(source).strings;
}
