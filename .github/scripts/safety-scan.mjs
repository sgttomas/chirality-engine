#!/usr/bin/env node
// Repository safety scan for chirality-engine (Node 24, zero dependencies).
// Checks tracked files for:
//   1. Merge conflict markers
//   2. Forbidden files (private keys, credentials, .env, .codex, session logs, binaries)
//   3. Core-layering invariant in crates/engine/src/

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const CONFLICT_START = '<'.repeat(7) + ' ';
const CONFLICT_SEP = '='.repeat(7);
const CONFLICT_END = '>'.repeat(7) + ' ';
const PRIVATE_KEY_RE = new RegExp('-----BEGIN ' + '(?:[A-Z0-9 ]+ )?PRIVATE KEY(?: BLOCK)?-----');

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
  // ELF
  if (buf[0] === 0x7f && buf[1] === 0x45 && buf[2] === 0x4c && buf[3] === 0x46) return true;
  // Mach-O (32/64-bit, big/little endian, universal fat)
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
  // Windows PE (MZ header in a binary file)
  if (buf[0] === 0x4d && buf[1] === 0x5a) return true;
  return false;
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
  // Ensure the preceding character is not an identifier char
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
  if (source[i] !== "'") return 0;
  // Escaped char literal: '\'', '\\', '\n', '\x7f', '\u{1234}'
  if (source[i + 1] === '\\') {
    let j = i + 2;
    while (j < source.length && source[j] !== "'" && source[j] !== '\n') {
      j += 1;
    }
    if (source[j] === "'") return j - i + 1;
    return 0;
  }
  // Single non-quote, non-newline char literal: '"', '/', 'a'
  if (
    i + 2 < source.length &&
    source[i + 1] !== "'" &&
    source[i + 1] !== '\n' &&
    source[i + 2] === "'"
  ) {
    return 3;
  }
  return 0;
}

function stripRustComments(source) {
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

    // Raw string literal
    const raw = matchRawStringStart(source, i);
    if (raw) {
      const closing = '"' + '#'.repeat(raw.hashes);
      const end = source.indexOf(closing, raw.contentStart);
      if (end === -1) {
        out += source.slice(i);
        break;
      }
      out += source.slice(i, end + closing.length);
      i = end + closing.length;
      continue;
    }

    // Standard string literal
    if (source[i] === '"') {
      let j = i + 1;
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
      out += source.slice(i, j);
      i = j;
      continue;
    }

    // Char / byte literal (avoids misreading '"' as starting a string, without catching lifetimes)
    const charLen = matchCharLiteralLength(source, i);
    if (charLen > 0) {
      out += source.slice(i, i + charLen);
      i += charLen;
      continue;
    }

    out += source[i];
    i += 1;
  }

  return out;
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
    for (let idx = 0; idx < lines.length; idx += 1) {
      const line = lines[idx].replace(/\r$/, '');
      if (
        line.startsWith(CONFLICT_START) ||
        line === CONFLICT_SEP ||
        line.startsWith(CONFLICT_END)
      ) {
        violations.push(`${file}:${idx + 1}: merge conflict marker`);
      }
      if (PRIVATE_KEY_RE.test(line)) {
        violations.push(`${file}:${idx + 1}: committed private key header`);
      }
    }

    if (isCoreEngineModule(file)) {
      coreModulesChecked += 1;
      const code = stripRustComments(text);
      const codeLines = code.split('\n');
      for (let idx = 0; idx < codeLines.length; idx += 1) {
        const line = codeLines[idx];
        if (line.includes('crate::assignment')) {
          violations.push(`${file}:${idx + 1}: core module references crate::assignment`);
        }
        if (line.includes('assignment::')) {
          violations.push(`${file}:${idx + 1}: core module references assignment::`);
        }
      }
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
