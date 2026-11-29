#!/usr/bin/env node
// Repository safety scan for chirality-engine (Node 24, zero dependencies).
// Checks tracked files for:
//   1. Merge conflict markers
//   2. Forbidden files and secrets (private keys, tokens, .env, .codex, session logs, binaries)
//   3. Core-layering invariant in crates/engine/src/

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const CONFLICT_START = '<'.repeat(7) + ' ';
const CONFLICT_SEP = '='.repeat(7);
const CONFLICT_END = '>'.repeat(7) + ' ';
const PRIVATE_KEY_RE = new RegExp('-----BEGIN ' + '(?:[A-Z0-9 ]+ )?PRIVATE KEY(?: BLOCK)?-----');
const TOKEN_PATTERNS = [
  { name: 'GitHub token', re: new RegExp('\\b' + '(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})\\b') },
  { name: 'OpenAI API key', re: new RegExp('\\b' + 'sk-(?:proj-)?[A-Za-z0-9_-]{32,}\\b') },
  { name: 'AWS access key', re: new RegExp('\\b' + 'AKIA[0-9A-Z]{16}\\b') },
];

const FORBIDDEN_PATH_PATTERNS = [
  {
    name: '.env file',
    test: (file) =>
      /(^|\/)\.env(\..+)?$/i.test(file) &&
      !/(^|\/)\.env\.(example|sample|template)$/i.test(file),
  },
  {
    name: '.codex directory or file',
    test: (file) => /(^|\/)\.codex(\/|$)/i.test(file),
  },
  {
    name: 'session record/log',
    test: (file) =>
      /(^|\/)rollout-[^/]+\.jsonl$/i.test(file) ||
      /(^|\/)sessions\/[^/]+\.(jsonl|ndjson|json)$/i.test(file) ||
      /(^|\/)transcript(_full)?\.jsonl$/i.test(file) ||
      /(^|\/)[^/]+\.session\.(json|jsonl)$/i.test(file),
  },
  {
    name: 'private key or credential file',
    test: (file) => {
      const base = path.posix.basename(file);
      return (
        /\.(pem|key|p12|pfx|jks|keystore)$/i.test(base) ||
        /^(id_rsa|id_ed25519|id_ecdsa|id_dsa|auth\.json|credentials\.json)$/i.test(base)
      );
    },
  },
  {
    name: 'binary or archive file',
    test: (file) =>
      /\.(exe|dll|dylib|so|dmg|pkg|zip|tar|tgz|gz|bz2|xz|7z|wasm|deb|rpm|msi|bin)$/i.test(file),
  },
];

function isBinaryBuffer(buf) {
  const limit = Math.min(buf.length, 8192);
  for (let i = 0; i < limit; i += 1) {
    if (buf[i] === 0) return true;
  }
  return false;
}

function isExecutableBinary(buf) {
  if (buf.length < 4 || !isBinaryBuffer(buf)) return false;
  if (buf[0] === 0x7f && buf[1] === 0x45 && buf[2] === 0x4c && buf[3] === 0x46) return true;
  const magic = buf.readUInt32BE(0);
  if (
    magic === 0xfeedface ||
    magic === 0xfeedfacf ||
    magic === 0xcefaedfe ||
    magic === 0xcffaedfe ||
    magic === 0xcafebabe ||
    magic === 0xbebafeca
  ) {
    return true;
  }
  if (buf[0] === 0x4d && buf[1] === 0x5a) return true;
  return false;
}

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

function stripRustCommentsAndStrings(source) {
  let out = '';
  let i = 0;
  let blockDepth = 0;

  while (i < source.length) {
    if (blockDepth > 0) {
      if (source[i] === '/' && source[i + 1] === '*') {
        blockDepth += 1;
        i += 2;
      } else if (source[i] === '*' && source[i + 1] === '/') {
        blockDepth -= 1;
        i += 2;
      } else {
        if (source[i] === '\n') out += '\n';
        i += 1;
      }
      continue;
    }

    // Line comment
    if (source[i] === '/' && source[i + 1] === '/') {
      while (i < source.length && source[i] !== '\n') i += 1;
      continue;
    }

    // Block comment
    if (source[i] === '/' && source[i + 1] === '*') {
      blockDepth = 1;
      i += 2;
      continue;
    }

    // Raw string literal (replace content with spaces preserving newlines)
    const raw = matchRawStringStart(source, i);
    if (raw) {
      const closing = '"' + '#'.repeat(raw.hashes);
      const end = source.indexOf(closing, raw.contentStart);
      if (end === -1) {
        out += preserveNewlines(source.slice(i));
        break;
      }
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

function lineNumberAt(text, index) {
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

function expandUseTree(treeText, prefixSegments) {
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
      results.push(...expandUseTree(item, nextPrefix));
    }
    return results;
  }
  // Drop trailing `as <alias>` (including raw identifiers like `as r#assign`)
  // so `state as assignment` resolves to `state`, while `assignment as r#assign` resolves to `assignment`.
  const withoutAlias = trimmed.replace(/\s+as\s+(?:r#)?[A-Za-z0-9_]+\s*$/, '').trim();
  const segs = withoutAlias.split('::').map((s) => s.trim()).filter(Boolean);
  if (segs.length === 1 && segs[0] === 'self') {
    return [prefixSegments];
  }
  return [[...prefixSegments, ...segs]];
}

function isForbiddenAssignmentImport(segments) {
  let i = 0;
  while (i < segments.length && (segments[i] === 'crate' || segments[i] === 'super' || segments[i] === 'self')) {
    i += 1;
  }
  return segments.length >= 2 && (segments[i] === 'assignment' || segments[i] === 'r#assignment');
}

function findCoreLayeringViolations(file, text) {
  const code = stripRustCommentsAndStrings(text);
  const found = [];

  // 1. Parse every `use <tree>;` statement (handles nested `{...}`, `as` aliases, `crate`/`super`/`self`).
  const useRe = /(?<![A-Za-z0-9_])use\s+([^;]+);/g;
  let u;
  while ((u = useRe.exec(code)) !== null) {
    const paths = expandUseTree(u[1], []);
    for (const segs of paths) {
      if (isForbiddenAssignmentImport(segs)) {
        found.push(`${file}:${lineNumberAt(code, u.index)}: core module imports ${segs.join('::')}`);
      }
    }
  }

  // 2. Scan non-`use` code for qualified paths (`crate::assignment`, `super::assignment`, `self::assignment`, `assignment::`).
  const nonUseCode = code.replace(/(?<![A-Za-z0-9_])use\s+[^;]+;/g, (m) => preserveNewlines(m));
  const pathPatterns = [
    {
      label: 'references crate/super/self::assignment',
      re: /(?<![A-Za-z0-9_])(?:crate|super|self)\s*::\s*assignment(?![A-Za-z0-9_])/g,
    },
    {
      label: 'references assignment::',
      re: /(?<![A-Za-z0-9_])assignment\s*::/g,
    },
  ];
  for (const { label, re } of pathPatterns) {
    let m;
    while ((m = re.exec(nonUseCode)) !== null) {
      found.push(`${file}:${lineNumberAt(nonUseCode, m.index)}: core module ${label}`);
    }
  }
  return found;
}

function isCoreEngineModule(file) {
  if (!file.startsWith('crates/engine/src/') || !file.endsWith('.rs')) return false;
  if (file === 'crates/engine/src/lib.rs') return false;
  if (file.startsWith('crates/engine/src/assignment/')) return false;
  if (file.startsWith('crates/engine/src/testkit/')) return false;
  return true;
}

function main() {
  const trackedRaw = execFileSync('git', ['ls-files', '-z'], {
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });
  const trackedFiles = trackedRaw.split('\0').filter(Boolean);

  const violations = [];
  let coreModulesChecked = 0;

  for (const file of trackedFiles) {
    for (const rule of FORBIDDEN_PATH_PATTERNS) {
      if (rule.test(file)) {
        violations.push(`${file}: forbidden ${rule.name}`);
      }
    }

    let stat;
    try {
      stat = fs.lstatSync(file);
    } catch {
      continue;
    }
    if (!stat.isFile()) continue;

    const buf = fs.readFileSync(file);
    if (isExecutableBinary(buf)) {
      violations.push(`${file}: forbidden executable binary`);
      continue;
    }
    if (isBinaryBuffer(buf)) continue;

    const text = buf.toString('utf8');
    const lines = text.split('\n');
    let inConflict = false;
    for (let idx = 0; idx < lines.length; idx += 1) {
      const line = lines[idx].replace(/\r$/, '');
      if (line.startsWith(CONFLICT_START)) {
        inConflict = true;
        violations.push(`${file}:${idx + 1}: merge conflict marker`);
      } else if (inConflict && line === CONFLICT_SEP) {
        violations.push(`${file}:${idx + 1}: merge conflict marker`);
      } else if (line.startsWith(CONFLICT_END)) {
        inConflict = false;
        violations.push(`${file}:${idx + 1}: merge conflict marker`);
      }
      if (PRIVATE_KEY_RE.test(line)) {
        violations.push(`${file}:${idx + 1}: committed private key header`);
      }
      for (const { name, re } of TOKEN_PATTERNS) {
        if (re.test(line)) {
          violations.push(`${file}:${idx + 1}: committed ${name}`);
        }
      }
    }

    if (isCoreEngineModule(file)) {
      coreModulesChecked += 1;
      violations.push(...findCoreLayeringViolations(file, text));
    }
  }

  if (coreModulesChecked < 16) {
    violations.push(
      `core-layering check: expected at least 16 core engine modules, checked ${coreModulesChecked}`
    );
  }

  if (violations.length > 0) {
    console.error('safety-scan failed:');
    for (const v of violations) {
      console.error(`  - ${v}`);
    }
    process.exit(1);
  }

  console.log(
    `safety-scan: ok (${trackedFiles.length} tracked files, ${coreModulesChecked} core engine modules checked)`
  );
}

main();
