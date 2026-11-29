# Working in chirality-engine

Read `SPEC.md` first. It says what the engine and the parts applications build
on are for, what they must do, and what they must not become. When the spec and
the code disagree, either the code is wrong or the spec needs changing: say
which.

## How to work

- Roles and shared workflows come from the Chirality Library
  (`sgttomas/chirality-library`). The selected edition is tag `library-v3.6.0`,
  commit `d0a2f4410b266d36df640d5c751f6834484f07bb`; changing it is a deliberate
  change.
- Learn from the references in `SPEC.md` before designing a part. T3 Code is
  the pattern; v4 is mostly what not to do.
- Keep modules small and single-purpose (about 600 lines at most). Types at
  every boundary; nothing crosses between engine and interface as hand-built
  JSON.
- Test what Codex really does: engine tests run the pinned Codex against a
  local stub model; interface tests use data the engine produced.
- Interface text: say what the person needs, once. No explanatory text,
  warnings or disclosures they did not ask for. No reviews of wording.

## Boundaries

- Development and tests use a scratch Codex home, never `~/.codex`.
- No agent signs in, enters or reads a credential. Live model turns need the
  owner's own sign-in.
- Ordinary packages from npm and crates.io may be added and are pinned in the
  lockfiles. Any other download (a binary, an archive) needs the owner's yes,
  naming the file, source and size.
- Do not commit secrets, Codex homes, session records or downloaded binaries.
- Any change to repository settings, branch protection, rulesets, or required
  checks requires the owner's approval first.
- Agents may read GitHub issues but never write them: no opening, commenting,
  labelling, reopening or closing.

## Git and pull requests

Branch from `main` with a prefix naming the author (`claude/`, `codex/`,
`gemini/`). Merge through a pull request. No force pushes or history rewrites.

Pull requests are change records, not test gates. Before a PR merges, three
things are required:

1. **Required check (`harness` in `.github/workflows/checks.yml`):** Safety
   scans run on every change — merge conflict markers, forbidden files and
   secrets (credentials, API tokens, private keys, `.env` files, Codex homes,
   session records, binaries), and the core-layering check (no file in
   `crates/engine/src/` outside `lib.rs`, `assignment/`, or `testkit/` imports
   or references `assignment`). On code changes, `harness` also runs
   `cargo check --workspace --locked` and `packages/ui` `npm run typecheck`;
   doc-only changes (root `*.md`, `LICENSE*`, and `docs/**/*.md`) run the
   safety scans alone. No product test suite runs in `harness`.
2. **Evidence by use:** The author exercises the engine or UI locally at the
   head commit and records that commit, the commands run, and safe-to-publish
   outputs in the PR. This repository is public; private evidence stays out of
   the PR and is kept where reviewers can read it until merge.
3. **Independent review:** Every PR is reviewed before merge; no agent approves
   its own work. The owner's session steering sets reviewer count and model
   diversity. For high-consequence changes — judged by effect, not file alone:
   Codex supplier pin or JSON-RPC wire/protocol handling,
   approvals/questions/access levels or tool/subagent permission boundaries,
   persistence/turn-session lifecycle or embedded memory bounds, or generated
   API/Tauri IPC contracts — each reviewer runs the decisive check or
   comparison themselves at the reviewed commit rather than relying on the
   author's record.

INTERLOCUTOR is not consulted on PRs or review rounds; it remains a seldom-used
second opinion for Agent 0 on consequential decisions.

## Merge and conflict management

These rules bind both merging and arming auto-merge:

- Agent 0 manages landing order and assigns conflict repair. A PR that merges
  cleanly is not updated or re-run merely because another PR touched the same
  file, **except** for overlapping high-consequence changes: while an earlier
  PR touching the same high-consequence area is open or armed, the later PR
  stays unarmed; once an earlier overlapping change lands on `main`, the later
  PR takes `main` and its reviewers repeat the decisive verification before it
  merges or is armed.
- **Failing `main` comes first:** Before merging or arming auto-merge, Agent 0
  checks open `nightly` / main-failure issues and the latest runs on `main`
  (absence of an issue does not prove `main` passed). A failing `main` is
  repaired or reverted before anything else merges or is armed, and
  already-armed PRs are disarmed. Only the repairing PR may merge.

## Post-merge, nightly, and release qualification

- `.github/workflows/checks.yml` (`harness`) runs again on every push to `main`
  and opens or updates a `nightly`-labelled issue if it fails on `main`.
- `.github/workflows/nightly.yml` runs the full suite
  (`cargo test --workspace --locked`, and in `packages/ui`: `npm ci`,
  `npm run typecheck`, `npm test`, `npm run consumer`) on `main` nightly and on
  Agent 0's dispatch after a batch of merges. A scheduled run is skipped
  **only** when the most recently finished `nightly.yml` run on `main` passed
  at `main`'s current head (a pass followed by a failure at the same head does
  not skip; manual dispatch never skips). A failure opens or reopens a
  `nightly`-labelled issue naming the commit and run URL.
- Live pinned Codex tests (`CHIRALITY_TEST_CODEX=... cargo test --workspace`),
  transcript re-recording on Codex pin changes, and downstream desktop app
  verification run once per release or Codex pin update, not per PR.
