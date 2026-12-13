import { stripRustCommentsAndStrings } from './rust-paths.mjs';

const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*)?test\b[^\]]*\]/g;

function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) if (text.charCodeAt(i) === 10) starts.push(i + 1);
  return starts;
}

// 1-based line of offset `index`.
function lineOf(starts, index) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= index) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

// The `}` closing the `{` at `open`, or -1.
function braceClose(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '{') depth += 1;
    else if (code[i] === '}' && (depth -= 1) === 0) return i;
  }
  return -1;
}

// The `]` closing the `[` at `open`, or -1.
function bracketClose(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '[') depth += 1;
    else if (code[i] === ']' && (depth -= 1) === 0) return i;
  }
  return -1;
}

// Past whitespace and further outer attributes from `i`.
function skipAttributes(code, i) {
  for (;;) {
    while (/\s/.test(code[i] ?? '')) i += 1;
    if (code[i] !== '#' || code[i + 1] === '!') return i;
    let open = i + 1;
    while (/\s/.test(code[open] ?? '')) open += 1;
    const close = code[open] === '[' ? bracketClose(code, open) : -1;
    if (close === -1) return i;
    i = close + 1;
  }
}

// Offsets `[start, end]` in stripped code of each item `#[cfg(test)]` gates,
// `semi` when it ends at `;`. A `;` inside `()` or `[]` (an array type) does
// not end the item's header.
function cfgTestSpans(code) {
  const spans = [];
  for (const m of code.matchAll(CFG_TEST)) {
    const from = skipAttributes(code, m.index + m[0].length);
    let depth = 0;
    let end = -1;
    let semi = false;
    for (let j = from; j < code.length; j += 1) {
      const c = code[j];
      if (c === '(' || c === '[') depth += 1;
      else if (c === ')' || c === ']') {
        if ((depth -= 1) < 0) break;
      } else if (depth === 0 && c === ';') {
        end = j;
        semi = true;
        break;
      } else if (depth === 0 && c === '{') {
        end = braceClose(code, j);
        break;
      } else if (depth === 0 && c === '}') break;
    }
    if (end !== -1) spans.push({ start: m.index, from, end, semi });
  }
  return spans;
}

// Only inline ranges are a source-level question. rustc resolves whole files.
export function cfgTestRanges(source) {
  const code = stripRustCommentsAndStrings(source);
  const starts = lineStarts(code);
  return cfgTestSpans(code).filter((s) => !s.semi)
    .map((s) => [lineOf(starts, s.start), lineOf(starts, s.end)]);
}

// Inner `#![cfg(...)]` attributes that gate a whole file on `test`.
const FILE_CFG_TEST = /#\s*!\s*\[\s*cfg\s*\(([^\]]*)\]/g;
export function fileGatedOnTest(text) {
  const code = stripRustCommentsAndStrings(text);
  return [...code.matchAll(FILE_CFG_TEST)].some((m) => /\btest\b/.test(m[1].replace(/not\s*\(\s*test\s*\)/g, '')));
}
