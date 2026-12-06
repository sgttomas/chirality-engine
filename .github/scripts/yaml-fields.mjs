// The entries of one block mapping in a workflow, read as YAML reads them:
// plain, single- and double-quoted keys with their escapes decoded, quoted
// and plain values without their comments, multi-line values folded. A line
// at the mapping's indent that is not such an entry, or a key given twice,
// is an error: what it means to a reader is not certain, so nothing is
// taken from it.

export const indentOf = (line) => line.length - line.trimStart().length;
const BLOCK = /^[|>](?:[1-9][+-]?|[+-][1-9]?)?\s*(?:#.*)?$/;
const PLAIN_KEY = /^([A-Za-z_][\w-]*)[ \t]*:(?=[ \t]|$)/;
const ESCAPES = {
  0: '\0', a: '\x07', b: '\b', t: '\t', '\t': '\t', n: '\n', v: '\v', f: '\f', r: '\r', e: '\x1b',
  ' ': ' ', '"': '"', '/': '/', '\\': '\\', N: '\u0085', _: ' ', L: ' ', P: ' ',
};
const HEX = { x: 2, u: 4, U: 8 };

// The quoted scalar `text` starts with: its decoded value and the text after
// its closing quote.
export function quoted(text) {
  const q = text[0];
  let out = '';
  for (let i = 1; i < text.length; i += 1) {
    const c = text[i];
    if (q === "'") {
      if (c !== "'") out += c;
      else if (text[i + 1] === "'") {
        out += "'";
        i += 1;
      } else return { value: out, rest: text.slice(i + 1) };
      continue;
    }
    if (c === '"') return { value: out, rest: text.slice(i + 1) };
    if (c !== '\\') {
      out += c;
      continue;
    }
    const e = text[i + 1];
    i += 1;
    if (e !== undefined && Object.hasOwn(ESCAPES, e)) {
      out += ESCAPES[e];
      continue;
    }
    const digits = HEX[e] ? text.slice(i + 1, i + 1 + HEX[e]) : '';
    if (!HEX[e] || !new RegExp(`^[0-9A-Fa-f]{${HEX[e]}}$`).test(digits)) throw new Error(`unknown escape \\${e ?? ''} in ${text}`);
    out += String.fromCodePoint(parseInt(digits, 16));
    i += HEX[e];
  }
  throw new Error(`unterminated quoted scalar: ${text}`);
}

// A scalar value without its quotes, escapes or trailing comment.
export function scalar(raw) {
  const v = raw.trim();
  if (v[0] !== '"' && v[0] !== "'") return v.replace(/(?:^|\s)#.*$/, '').trim();
  const { value, rest } = quoted(v);
  if (rest.trim() !== '' && !/^\s+#/.test(rest)) throw new Error(`text after a quoted value: ${v}`);
  return value;
}

// One entry's line, from its key: `{ key, raw }`, the key decoded and `raw`
// what follows its `:`.
export function entry(text) {
  if (text[0] === '"' || text[0] === "'") {
    const { value, rest } = quoted(text);
    const colon = /^[ \t]*:/.exec(rest);
    if (!colon) throw new Error(`not a mapping entry: ${text}`);
    return { key: value, raw: rest.slice(colon[0].length).trim() };
  }
  const m = PLAIN_KEY.exec(text);
  if (!m) throw new Error(`not a mapping entry: ${text}`);
  return { key: m[1], raw: text.slice(m[0].length).trim() };
}

// The entries at `fieldIndent` among lines `from` to `end`: `[{ key, line,
// value }]` (0-based lines), a block scalar's value being its lines, dedented.
export function mappingEntries(lines, isNode, from, end, fieldIndent) {
  const out = [];
  const seen = new Set();
  for (let i = from; i < end; i += 1) {
    if (!isNode[i] || indentOf(lines[i]) !== fieldIndent || lines[i].trim() === '') continue;
    let parsed;
    try {
      parsed = entry(lines[i].trim());
    } catch (err) {
      throw new Error(`line ${i + 1}: ${err.message}`);
    }
    const { key, raw } = parsed;
    if (seen.has(key)) throw new Error(`${key} is given twice at line ${i + 1}`);
    seen.add(key);
    const body = [];
    for (let j = i + 1; j < end && (lines[j].trim() === '' || indentOf(lines[j]) > fieldIndent); j += 1) body.push(lines[j]);
    if (BLOCK.test(raw)) {
      const pad = Math.min(...body.filter((b) => b.trim() !== '').map(indentOf));
      out.push({ key, line: i, value: body.map((b) => b.slice(Number.isFinite(pad) ? pad : 0)).join('\n') });
      continue;
    }
    // A value continued on deeper lines is one value, folded.
    const more = raw === '' || raw.startsWith('#') ? [] : body.map((b) => b.trim()).filter((b) => b !== '' && !b.startsWith('#'));
    try {
      out.push({ key, line: i, value: scalar([raw, ...more].join(' ')) });
    } catch (err) {
      throw new Error(`line ${i + 1}: ${err.message}`);
    }
  }
  return out;
}

// The same entries as `Map<key, value>`.
export function mappingFields(lines, isNode, from, end, fieldIndent) {
  return new Map(mappingEntries(lines, isNode, from, end, fieldIndent).map((e) => [e.key, e.value]));
}
