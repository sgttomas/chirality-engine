// Rust source reading shared by safety-scan.mjs and boundary-check.mjs, so the
// core-layering rule and the Module dependency rule read paths the same way.

export function preserveNewlines(slice) {
  return slice.replace(/[^\n]/g, ' ');
}

function matchRawStringStart(source, i) {
  // Matches r"...", r#"..."#, br"...", br#"..."#, cr"...", cr#"..."#
  let j = i;
  if ((source[j] === 'b' || source[j] === 'c') && source[j + 1] === 'r') {
    j += 2;
  } else if (source[j] === 'r') {
    j += 1;
  } else {
    return null;
  }
  if (i > 0 && /[A-Za-z0-9_]/.test(source[i - 1])) {
    return null;
  }
  let hashes = 0;
  while (j < source.length && source[j] === '#') {
    hashes += 1;
    j += 1;
  }
  if (source[j] !== '"') return null;
  return { contentStart: j + 1, hashes };
}

function matchCharLiteralLength(source, i) {
  // Matches 'x', '\'', '\\', '\n', '\x7f', '\u{1234}' (and byte char b'...')
  let start = i;
  if (source[start] === 'b' && source[start + 1] === "'" && (start === 0 || !/[A-Za-z0-9_]/.test(source[start - 1]))) {
    start += 1;
  }
  if (source[start] !== "'") return 0;
  if (source[start + 1] === '\\') {
    // Skip the backslash AND the escaped character (handles '\'' and '\\')
    let j = start + 3;
    if (source[start + 2] === 'x' || source[start + 2] === 'u') {
      while (j < source.length && source[j] !== "'" && source[j] !== '\n') {
        j += 1;
      }
    }
    if (source[j] === "'") return j - i + 1;
    return 0;
  }
  if (
    start + 2 < source.length &&
    source[start + 1] !== "'" &&
    source[start + 1] !== '\n' &&
    source[start + 2] === "'"
  ) {
    return start + 3 - i;
  }
  return 0;
}

// `onComment(start, end)` and `onString(start, end)`, when given, receive
// each comment's and each string literal's span.
export function stripRustCommentsAndStrings(source, onComment, onString) {
  let out = '';
  let i = 0;
  let blockDepth = 0;
  let blockStart = 0;

  while (i < source.length) {
    if (blockDepth > 0) {
      if (source[i] === '/' && source[i + 1] === '*') {
        blockDepth += 1;
        i += 2;
      } else if (source[i] === '*' && source[i + 1] === '/') {
        blockDepth -= 1;
        i += 2;
        if (blockDepth === 0) onComment?.(blockStart, i);
      } else {
        if (source[i] === '\n') out += '\n';
        i += 1;
      }
      continue;
    }

    // Line comment
    if (source[i] === '/' && source[i + 1] === '/') {
      const start = i;
      while (i < source.length && source[i] !== '\n') i += 1;
      onComment?.(start, i);
      continue;
    }

    // Block comment
    if (source[i] === '/' && source[i + 1] === '*') {
      blockDepth = 1;
      blockStart = i;
      i += 2;
      continue;
    }

    // Raw string literal (replace content with spaces preserving newlines)
    const raw = matchRawStringStart(source, i);
    if (raw) {
      const closing = '"' + '#'.repeat(raw.hashes);
      const end = source.indexOf(closing, raw.contentStart);
      if (end === -1) {
        onString?.(i, source.length);
        out += preserveNewlines(source.slice(i));
        break;
      }
      onString?.(i, end + closing.length);
      out += '""' + preserveNewlines(source.slice(i, end + closing.length));
      i = end + closing.length;
      continue;
    }

    // Standard / byte / C string literal
    if (
      source[i] === '"' ||
      ((source[i] === 'b' || source[i] === 'c') &&
        source[i + 1] === '"' &&
        (i === 0 || !/[A-Za-z0-9_]/.test(source[i - 1])))
    ) {
      const quoteStart = source[i] === '"' ? i : i + 1;
      let j = quoteStart + 1;
      while (j < source.length) {
        if (source[j] === '\\' && j + 1 < source.length) {
          j += 2;
          continue;
        }
        if (source[j] === '"') {
          j += 1;
          break;
        }
        j += 1;
      }
      onString?.(i, j);
      out += '""' + preserveNewlines(source.slice(i, j));
      i = j;
      continue;
    }

    // Char / byte literal
    const charLen = matchCharLiteralLength(source, i);
    if (charLen > 0) {
      out += "''";
      i += charLen;
      continue;
    }

    out += source[i];
    i += 1;
  }

  return out;
}

export function lineNumberAt(text, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (text[i] === '\n') line += 1;
  }
  return line;
}

function splitTopLevelCommas(text) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === '{') depth += 1;
    else if (text[i] === '}') depth = Math.max(0, depth - 1);
    else if (text[i] === ',' && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts;
}

// Each path a `use` tree imports, with the name it is bound to when an
// `as` alias renames it: `{ segs, alias }`.
function useItems(treeText, prefixSegments) {
  const trimmed = treeText.trim();
  if (!trimmed) return [];
  const braceIdx = trimmed.indexOf('{');
  if (braceIdx !== -1 && trimmed.endsWith('}')) {
    const head = trimmed.slice(0, braceIdx).replace(/::\s*$/, '').trim();
    const inner = trimmed.slice(braceIdx + 1, -1);
    const headSegs = head
      ? head.split('::').map((s) => s.trim()).filter(Boolean)
      : [];
    const nextPrefix = [...prefixSegments, ...headSegs];
    const results = [];
    for (const item of splitTopLevelCommas(inner)) {
      results.push(...useItems(item, nextPrefix));
    }
    return results;
  }
  // Drop trailing `as <alias>` (including raw identifiers like `as r#assign`)
  // so `state as assignment` resolves to `state`, while `assignment as r#assign` resolves to `assignment`.
  const as = /\s+as\s+(?:r#)?([A-Za-z0-9_]+)\s*$/.exec(trimmed);
  const alias = as && as[1] !== '_' ? as[1] : null;
  const withoutAlias = as ? trimmed.slice(0, as.index).trim() : trimmed;
  const segs = withoutAlias.split('::').map((s) => s.trim()).filter(Boolean);
  if (segs.length === 1 && segs[0] === 'self') {
    return [{ segs: prefixSegments, alias }];
  }
  return [{ segs: [...prefixSegments, ...segs], alias }];
}

export function expandUseTree(treeText, prefixSegments) {
  return useItems(treeText, prefixSegments).map((item) => item.segs);
}

const USE_RE = /(?<![A-Za-z0-9_])use\s+([^;]+);/g;
const RELATIVE_HEADS = new Set(['crate', 'super', 'self']);

function stripRaw(segment) {
  return segment.startsWith('r#') ? segment.slice(2) : segment;
}

// Local names bound to the crate root or to an ancestor module
// (`use crate as root;`, `use super::{self as up};`, `extern crate self as
// root;`), each with the relative path it stands for.
export function relativeAliases(code) {
  const aliases = new Map();
  const ext = /(?<![A-Za-z0-9_])extern\s+crate\s+self\s+as\s+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)\s*;/g;
  let e;
  while ((e = ext.exec(code)) !== null) aliases.set(e[1], ['crate']);
  const items = [];
  USE_RE.lastIndex = 0;
  let u;
  while ((u = USE_RE.exec(code)) !== null) items.push(...useItems(u[1], []).filter((it) => it.alias && it.segs.length > 0));
  for (let changed = true; changed;) {
    changed = false;
    for (const it of items) {
      if (aliases.has(it.alias) || !it.segs.every((s) => RELATIVE_HEADS.has(s) || aliases.has(s))) continue;
      aliases.set(it.alias, it.segs.flatMap((s) => aliases.get(s) ?? [s]));
      changed = true;
    }
  }
  return aliases;
}

function namesModule(segments, moduleSegments, aliases) {
  let i = 0;
  while (i < segments.length && (RELATIVE_HEADS.has(segments[i]) || aliases.has(segments[i]))) i += 1;
  return moduleSegments.every((seg, k) => stripRaw(segments[i + k] ?? '') === seg);
}

function escapeRe(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

// Every reference in stripped Rust `code` to the crate module `moduleSegments`
// (e.g. ['assignment']), by any relative head or a local alias of one: `use`
// trees (nested braces, aliases, `crate`/`super`/`self`, and the module
// alone, as `use <module> as <alias>;` names it),
// `crate|super|self::<module>` and bare `<module>::`. With ['assignment'] this is the safety scan's core-layering rule.
export function findModuleReferences(code, moduleSegments) {
  const found = [];
  const aliases = relativeAliases(code);
  const heads = ['crate', 'super', 'self', ...aliases.keys()].join('|');
  USE_RE.lastIndex = 0;
  let u;
  while ((u = USE_RE.exec(code)) !== null) {
    for (const segs of expandUseTree(u[1], [])) {
      if (namesModule(segs, moduleSegments, aliases)) {
        found.push({ line: lineNumberAt(code, u.index), kind: 'imports', path: segs.join('::') });
      }
    }
  }
  const nonUseCode = code.replace(/(?<![A-Za-z0-9_])use\s+[^;]+;/g, (m) => preserveNewlines(m));
  const name = moduleSegments.map(escapeRe).join('\\s*::\\s*');
  const moduleLabel = moduleSegments.join('::');
  const pathPatterns = [
    {
      label: `references crate/super/self::${moduleLabel}`,
      re: new RegExp(`(?<![A-Za-z0-9_])(?:${heads})\\s*::\\s*${name}(?![A-Za-z0-9_])`, 'g'),
    },
    {
      label: `references ${moduleLabel}::`,
      re: new RegExp(`(?<![A-Za-z0-9_])${name}\\s*::`, 'g'),
    },
  ];
  for (const { label, re } of pathPatterns) {
    let m;
    while ((m = re.exec(nonUseCode)) !== null) {
      found.push({ line: lineNumberAt(nonUseCode, m.index), kind: label });
    }
  }
  return found;
}

// Every `crate::`, `self::` or `super::` path in stripped Rust `code`, from
// `use` trees and from qualified paths elsewhere, resolved against the file's
// own module path to segments from the crate root.
export function findAnchoredPaths(code, fileModulePath) {
  const aliases = relativeAliases(code);
  const resolve = (named) => {
    const segs = aliases.has(named[0]) ? [...aliases.get(named[0]), ...named.slice(1)] : named;
    if (segs.length === 0 || !RELATIVE_HEADS.has(segs[0])) return null;
    let base = segs[0] === 'crate' ? [] : [...fileModulePath];
    let i = segs[0] === 'crate' ? 1 : 0;
    if (segs[0] === 'self') i = 1;
    while (segs[i] === 'super') {
      if (base.length === 0) return null;
      base = base.slice(0, -1);
      i += 1;
    }
    return [...base, ...segs.slice(i).map(stripRaw)];
  };
  const found = [];
  USE_RE.lastIndex = 0;
  let u;
  while ((u = USE_RE.exec(code)) !== null) {
    for (const segs of expandUseTree(u[1], [])) {
      const abs = resolve(segs);
      if (abs) found.push({ line: lineNumberAt(code, u.index), segments: abs, text: segs.join('::') });
    }
  }
  const nonUseCode = code.replace(/(?<![A-Za-z0-9_])use\s+[^;]+;/g, (m) => preserveNewlines(m));
  const heads = ['crate', 'self', 'super', ...aliases.keys()].join('|');
  const re = new RegExp(`(?<![A-Za-z0-9_:])((?:${heads})(?:\\s*::\\s*(?:r#)?[A-Za-z_][A-Za-z0-9_]*)+)`, 'g');
  let m;
  while ((m = re.exec(nonUseCode)) !== null) {
    const segs = m[1].split('::').map((s) => s.trim());
    const abs = resolve(segs);
    if (abs) found.push({ line: lineNumberAt(nonUseCode, m.index), segments: abs, text: segs.join('::') });
  }
  return found;
}
