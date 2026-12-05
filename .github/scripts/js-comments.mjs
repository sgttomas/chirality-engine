// The comments of TypeScript or JavaScript source, as `[start, end]` spans:
// string, template and regular-expression text is skipped, a template's
// `${...}` is read as code, and with `jsx` an element's text is skipped
// while its `{...}` children and attributes are read as code.

import { REGEX_KEYWORDS, REGEX_PRECEDERS, regexEnd } from './js-imports.mjs';

const WORD = /[A-Za-z0-9_$]/;
// Words after which an expression, so a regular expression or element, starts.
const EXPR_KEYWORDS = new Set([...REGEX_KEYWORDS, 'default']);

export function jsCommentSpans(source, { jsx = false } = {}) {
  const spans = [];
  const n = source.length;
  let i = 0;
  // The last token of code read: a word, a punctuator, or ')' for a value.
  let last = '';

  const exprStart = () => {
    if (last === '') return true;
    if (WORD.test(last[0])) return EXPR_KEYWORDS.has(last);
    return REGEX_PRECEDERS.has(last[last.length - 1]);
  };

  const comment = () => {
    const start = i;
    if (source[i + 1] === '/') {
      while (i < n && source[i] !== '\n') i += 1;
    } else {
      const end = source.indexOf('*/', i + 2);
      i = end === -1 ? n : end + 2;
    }
    spans.push([start, i]);
  };

  const quoted = (q, multiline) => {
    i += 1;
    while (i < n && source[i] !== q && (multiline || source[i] !== '\n')) i += !multiline && source[i] === '\\' ? 2 : 1;
    if (source[i] === q) i += 1;
  };

  // Code up to the `}` that closes an enclosing `{` (when `closes`), or the end.
  const code = (closes) => {
    let depth = 0;
    while (i < n) {
      const c = source[i];
      if (c === '/' && (source[i + 1] === '/' || source[i + 1] === '*')) {
        comment();
        continue;
      }
      if (c === '"' || c === "'") {
        quoted(c, false);
        last = ')';
        continue;
      }
      if (c === '`') {
        template();
        last = ')';
        continue;
      }
      if (c === '/' && exprStart()) {
        const end = regexEnd(source, i);
        if (end !== -1) {
          i = end;
          last = ')';
          continue;
        }
      }
      if (jsx && c === '<' && exprStart() && elementStarts()) {
        element();
        last = ')';
        continue;
      }
      if (/\s/.test(c)) {
        i += 1;
        continue;
      }
      if (WORD.test(c)) {
        const from = i;
        while (i < n && WORD.test(source[i])) i += 1;
        last = source.slice(from, i);
        continue;
      }
      if (c === '{') depth += 1;
      if (c === '}') {
        if (depth === 0 && closes) {
          i += 1;
          return;
        }
        depth -= 1;
      }
      last = c;
      i += 1;
    }
  };

  const nested = () => {
    const saved = last;
    last = '';
    code(true);
    last = saved;
  };

  const template = () => {
    i += 1;
    while (i < n) {
      if (source[i] === '\\') i += 2;
      else if (source[i] === '`') {
        i += 1;
        return;
      } else if (source[i] === '$' && source[i + 1] === '{') {
        i += 2;
        nested();
      } else i += 1;
    }
  };

  // `<` opens an element or fragment, not a TypeScript generic like `<T,>`.
  const elementStarts = () => {
    const m = /^<(>|[A-Za-z_$][\w$.:-]*)(\s*)(.?)/.exec(source.slice(i, i + 200));
    if (!m) return false;
    if (m[1] === '>') return true;
    return !(m[3] === ',' || (m[2] && /^extends\b/.test(source.slice(i + m[0].length - 1))));
  };

  const element = () => {
    i += 1;
    if (source[i] === '>') {
      i += 1;
      children();
      return;
    }
    while (i < n) {
      const c = source[i];
      if (c === '/' && source[i + 1] === '>') {
        i += 2;
        return;
      }
      if (c === '>') {
        i += 1;
        children();
        return;
      }
      if (c === '/' && (source[i + 1] === '/' || source[i + 1] === '*')) comment();
      else if (c === '{') {
        i += 1;
        nested();
      } else if (c === '"' || c === "'") quoted(c, true);
      else i += 1;
    }
  };

  const children = () => {
    while (i < n) {
      const c = source[i];
      if (c === '<' && source[i + 1] === '/') {
        const end = source.indexOf('>', i);
        i = end === -1 ? n : end + 1;
        return;
      }
      if (c === '<') element();
      else if (c === '{') {
        i += 1;
        nested();
      } else i += 1;
    }
  };

  code(false);
  return spans;
}
