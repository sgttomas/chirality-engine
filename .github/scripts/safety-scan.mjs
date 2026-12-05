#!/usr/bin/env node
// Repository safety scan for chirality-engine (Node 24, zero dependencies).
// Checks tracked files for:
//   1. Merge conflict markers
//   2. Forbidden files and secrets (private keys, tokens, .env, .codex, session logs, binaries)
//   3. Core-layering invariant in crates/engine/src/
//   4. Source-comment hygiene (comment-check.mjs)

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { checkComments, formatProblem, isChecked, isExcluded } from './comment-check.mjs';
import { findModuleReferences, stripRustCommentsAndStrings } from './rust-paths.mjs';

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

function findCoreLayeringViolations(file, text) {
  const code = stripRustCommentsAndStrings(text);
  return findModuleReferences(code, ['assignment']).map((r) =>
    r.kind === 'imports'
      ? `${file}:${r.line}: core module imports ${r.path}`
      : `${file}:${r.line}: core module ${r.kind}`
  );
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
  let commentsChecked = 0;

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

    if (isChecked(file) && !isExcluded(file)) {
      commentsChecked += 1;
      violations.push(...checkComments(file, text).map((p) => formatProblem(file, p)));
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
    `safety-scan: ok (${trackedFiles.length} tracked files, ${coreModulesChecked} core engine modules checked, ${commentsChecked} source files' comments checked)`
  );
}

main();
