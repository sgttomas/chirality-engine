#!/usr/bin/env node
// Disarms every armed pull request (DEL-01-02 REQ-007): lists the open pull
// requests with auto-merge enabled, disables it on each, then lists again and
// fails unless none is left armed. Node 24, zero dependencies.
//
//   GITHUB_TOKEN=... GITHUB_REPOSITORY=owner/name node .github/scripts/disarm-armed-prs.mjs
//
// `GITHUB_GRAPHQL_URL` names the GraphQL endpoint (GitHub's by default).

import path from 'node:path';
import { pathToFileURL } from 'node:url';

const OPEN_PRS = `query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: 100, after: $cursor) {
      nodes { id number autoMergeRequest { enabledAt } }
      pageInfo { hasNextPage endCursor }
    }
  }
}`;

const DISARM = `mutation($id: ID!) {
  disablePullRequestAutoMerge(input: { pullRequestId: $id }) {
    pullRequest { number autoMergeRequest { enabledAt } }
  }
}`;

export function client({ url, token, fetchImpl = fetch }) {
  return async (query, variables) => {
    const response = await fetchImpl(url, {
      method: 'POST',
      headers: { authorization: `bearer ${token}`, 'content-type': 'application/json', 'user-agent': 'disarm-armed-prs' },
      body: JSON.stringify({ query, variables }),
    });
    const body = await response.json().catch(() => null);
    if (!response.ok || !body || body.errors?.length) {
      const why = body?.errors?.map((e) => e.message).join('; ') || `HTTP ${response.status}`;
      throw new Error(why);
    }
    return body.data;
  };
}

// Every open pull request with auto-merge enabled, across all pages.
export async function armed(graphql, owner, name) {
  const out = [];
  let cursor = null;
  for (;;) {
    const page = (await graphql(OPEN_PRS, { owner, name, cursor })).repository.pullRequests;
    out.push(...page.nodes.filter((pr) => pr.autoMergeRequest));
    if (!page.pageInfo.hasNextPage) return out;
    cursor = page.pageInfo.endCursor;
  }
}

export async function disarmAll({ graphql, repository, log = console.log }) {
  const [owner, name] = repository.split('/');
  if (!owner || !name) throw new Error(`repository "${repository}" is not owner/name`);
  const before = await armed(graphql, owner, name);
  const failures = [];
  for (const pr of before) {
    try {
      await graphql(DISARM, { id: pr.id });
      log(`disarmed #${pr.number}`);
    } catch (err) {
      failures.push(`#${pr.number}: ${err.message}`);
    }
  }
  const left = await armed(graphql, owner, name);
  return { disarmed: before.map((pr) => pr.number).filter((n) => !left.some((pr) => pr.number === n)), left: left.map((pr) => pr.number), failures };
}

async function main() {
  const token = process.env.GITHUB_TOKEN;
  const repository = process.env.GITHUB_REPOSITORY;
  if (!token || !repository) {
    console.error('disarm-armed-prs: GITHUB_TOKEN and GITHUB_REPOSITORY are required');
    process.exit(2);
  }
  const graphql = client({ url: process.env.GITHUB_GRAPHQL_URL || 'https://api.github.com/graphql', token });
  let result;
  try {
    result = await disarmAll({ graphql, repository });
  } catch (err) {
    console.error(`disarm-armed-prs: ${err.message}`);
    process.exit(1);
  }
  for (const f of result.failures) console.error(`disarm-armed-prs: could not disarm ${f}`);
  if (result.left.length > 0) {
    console.error(`disarm-armed-prs: still armed: ${result.left.map((n) => `#${n}`).join(', ')}`);
    process.exit(1);
  }
  console.log(`disarm-armed-prs: ${result.disarmed.length} disarmed; no open pull request is armed`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  await main();
}
