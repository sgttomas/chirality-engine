// Preserve lines while stripping comments and literals for the gate.

function preserveNewlines(slice) {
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
