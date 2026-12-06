#!/usr/bin/env node
// Repository safety scan for chirality-engine (Node 24, zero dependencies).
// Checks tracked files for:
//   1. Merge conflict markers
//   2. Forbidden files and secrets (private keys, tokens, .env, .codex, session logs, binaries)
//   3. Core-layering invariant: in crates/core/src/ once it holds a tracked
//      Rust file, in crates/engine/src/ until then
//   4. Source-comment hygiene (comment-check.mjs)

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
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

// The fewest core modules the core-layering check may hold; never lowered.
export const CORE_FLOOR = 16;
const CORE_ROOT = 'crates/core/src/';
const ENGINE_ROOT = 'crates/engine/src/';

function isCoreEngineModule(file) {
  if (!file.startsWith(ENGINE_ROOT) || !file.endsWith('.rs')) return false;
  if (file === `${ENGINE_ROOT}lib.rs`) return false;
  if (file.startsWith(`${ENGINE_ROOT}assignment/`)) return false;
  if (file.startsWith(`${ENGINE_ROOT}testkit/`)) return false;
  return true;
}

// Once the core crate exists the assignment wiring lives in the assembly, so
// every core file, lib.rs among them, is held.
function isCoreCrateModule(file) {
  return file.startsWith(CORE_ROOT) && file.endsWith('.rs') && !file.startsWith(`${CORE_ROOT}testkit/`);
}

// The root the core-layering check holds for these tracked files, and which
// of its files are core modules.
export function coreLayering(trackedFiles) {
  return trackedFiles.some((f) => f.startsWith(CORE_ROOT) && f.endsWith('.rs'))
    ? { root: CORE_ROOT, isCore: isCoreCrateModule }
    : { root: ENGINE_ROOT, isCore: isCoreEngineModule };
}

function main() {
  const trackedRaw = execFileSync('git', ['ls-files', '-z'], {
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });
  const trackedFiles = trackedRaw.split('\0').filter(Boolean);
  const layering = coreLayering(trackedFiles);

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

    if (layering.isCore(file)) {
      coreModulesChecked += 1;
      violations.push(...findCoreLayeringViolations(file, text));
    }
  }

  if (coreModulesChecked < CORE_FLOOR) {
    violations.push(
      `core-layering check: expected at least ${CORE_FLOOR} core modules in ${layering.root}, checked ${coreModulesChecked}`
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
    `safety-scan: ok (${trackedFiles.length} tracked files, ${coreModulesChecked} core modules checked in ${layering.root}, ${commentsChecked} source files' comments checked)`
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main();
}
