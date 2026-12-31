#!/usr/bin/env node
// What a run of release.yml builds, and whether it publishes it (docs/adr/0014-ci-and-pre-releases.md). The `plan` job runs
// this in a checkout with every commit and tag, and the other jobs read what it writes to $GITHUB_OUTPUT.
//
//   node scripts/ci/release-plan.mjs <file with the tags of the published releases, one a line>
//   node scripts/ci/release-plan.mjs <the same file, read again> <tag>    fails when the tag can no longer be published
//
// - A push to main publishes by itself, when something that goes into a release has changed since the last one published
//   (SHIPS_NOTHING). The version follows from `.github/release.json`:
//     stage    "pre" for vX.Y.Z-pre.N, "preview" for v0.Y.Z, "stable" for vX.Y.Z from 1.0.0 on. A release below 1.0.0 is a
//              pre-release on GitHub whatever its name, and an installed Coy takes it for one;
//     version  the lowest X.Y.Z the next release may take. It is never below the last pre-release's, and once a version without
//              -pre is out, never below that one raised by the strongest change merged since, read from the pull requests' titles.
//   A run that finds nothing to publish builds nothing either.
// - A tag named in a manual run on main publishes that version: the commit the tag is on, or main's tip for a new tag. No other
//   run publishes, a pushed tag's neither: a release proves that this workflow on main made it, and an installed Coy takes no
//   other (docs/adr/0028).
// - A pull request, or a manual run without a tag, is a rehearsal: it builds and packs the commit and publishes nothing.
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { appendFileSync, readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

import { workspaceVersion } from '../check-release-version.mjs';

/** Paths that go into no archive. A change to these alone waits for the next release; a change to any other is due one. */
const SHIPS_NOTHING = [
  /^(\.github|benchmarks|changelog|design|docs|packages)\//,
  // The packer and the lists it packs from decide what an archive holds, and so does the script that builds Windows' shell.
  /^scripts\/(?!(npm-runtime-assets|npm-platforms|core-layout|shell\/tools)\.mjs$)/,
  // At the root: texts for readers (NOTICE.md goes into every archive), settings of the tools, and the Node manifests, whose
  // one shipped value, the version, is stamped by the build.
  /^(?!NOTICE\.md$)[^/]+\.md$/,
  /^(\.[^/]+|biome\.json|dprint\.json|package(-lock)?\.json)$/,
  /^native\/(\.config\/|rustfmt\.toml$)/,
  // Tests, and the crates that only tests and measurements link.
  /^native\/.+\/([a-z0-9_]+_)?(tests|benches|examples)(\/|\.rs$)/,
  /^native\/core\/crates\/(mixdog-(alloc-report|core-replays|core-session-replays|testkit)|mixdog-rt\/feature-off)\//,
  /\.test\.m?[jt]s$/,
];
export const ships = (path) => !SHIPS_NOTHING.some((nothing) => nothing.test(path));

const IDENT = '(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)';
const VERSION_TAG = new RegExp(
  `^v(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)(?:-(${IDENT}(?:\\.${IDENT})*))?$`
);

/** A version tag's parts, or null for any other name (the runtime releases, voice-runtime-v1.10.2). */
export function parseTag(tag) {
  const match = VERSION_TAG.exec(tag);
  if (!match) return null;
  return { tag, core: match.slice(1, 4).map(Number), pre: match[4]?.split('.') ?? null };
}

/** Semantic Versioning's order: numbers by value, a pre-release before its version. */
export function compareVersions(a, b) {
  for (const [i, part] of a.core.entries()) if (part !== b.core[i]) return part - b.core[i];
  if (!a.pre || !b.pre) return Number(!a.pre) - Number(!b.pre);
  for (let i = 0; i < Math.max(a.pre.length, b.pre.length); i += 1) {
    const [left, right] = [a.pre[i], b.pre[i]];
    if (left === right) continue;
    if (left === undefined || right === undefined) return left === undefined ? -1 : 1;
    const [leftNumber, rightNumber] = [left, right].map((ident) => /^\d+$/.test(ident));
    if (leftNumber && rightNumber) return Number(left) - Number(right);
    if (leftNumber !== rightNumber) return leftNumber ? -1 : 1;
    return left < right ? -1 : 1;
  }
  return 0;
}
const newest = (versions) =>
  versions.reduce((best, one) => (!best || compareVersions(one, best) > 0 ? one : best), null);

/** Whether GitHub is told that a version is a pre-release. coy-release (native/install) asks for the next version by the same rule. */
export const isPrerelease = ({ core, pre }) => Boolean(pre) || core[0] === 0;

/** Why a version cannot be published any more, or null. A release is never replaced, and none comes after a newer one. */
export function tooLate(tag, published) {
  if (published.includes(tag)) return `${tag} is published already, and a release is never replaced`;
  const last = newest(published.map(parseTag).filter(Boolean));
  return last && compareVersions(parseTag(tag), last) < 0
    ? `${last.tag} is published, and ${tag} comes before it`
    : null;
}

const TITLE =
  /^(?<type>feat|fix|perf|docs|ci|tests?|chore|refactor|build|style|revert)(?:\([^)]*\))?(?<breaking>!)?:\s+(?<text>.+)$/i;
/** What a merged change says of itself: "breaking", "feat", "fix" or "other", and its title without that prefix. */
export function describeChange({ title, message = title }) {
  const { type = '', breaking, text = title } = TITLE.exec(title)?.groups ?? {};
  if (breaking || /^BREAKING[ -]CHANGE:/m.test(message)) return { kind: 'breaking', text };
  const kind = { feat: 'feat', fix: 'fix', perf: 'fix' }[type.toLowerCase()] ?? 'other';
  return { kind, text };
}

/** The version after `core`: a breaking change raises the major version, or the minor one before 1.0.0; a feature the minor. */
export function raise([major, minor, patch], kinds) {
  if (kinds.includes('breaking') && major > 0) return [major + 1, 0, 0];
  if (kinds.includes('breaking') || kinds.includes('feat')) return [major, minor + 1, 0];
  return [major, minor, patch + 1];
}

/** The stages of Coy, and which versions each may have. */
const STAGES = { pre: () => true, preview: ([major]) => major === 0, stable: ([major]) => major > 0 };

/**
 * The tag a push to main publishes next.
 * @param {{stage: string, version: string}} line `.github/release.json`
 * @param {{published: string[], tags: string[], kindsSince: (tag: string) => string[]}} history `published`: the tags of the
 *   releases that are out; `tags`: every tag of the repository, since a pushed tag whose run failed keeps its number taken;
 *   `kindsSince`: the kinds of the changes merged since a tag.
 */
export function nextTag({ stage, version }, { published, tags, kindsSince }) {
  const floor = parseTag(`v${version}`);
  if (!Object.hasOwn(STAGES, stage) || !floor || floor.pre)
    throw new Error('.github/release.json needs "stage" ("pre", "preview" or "stable") and "version" (X.Y.Z)');
  const out = published.map(parseTag).filter(Boolean);
  const whole = newest(out.filter((one) => !one.pre));
  const cores = [floor.core];
  if (out.length) cores.push(newest(out).core);
  if (whole) cores.push(raise(whole.core, kindsSince(whole.tag)));
  let { core } = newest(cores.map((one) => ({ core: one, pre: null })));
  if (!STAGES[stage](core))
    throw new Error(
      `the next version is ${core.join('.')}, and the stage "${stage}" in .github/release.json is for ${stage === 'preview' ? 'those below 1.0.0' : 'those from 1.0.0 on'}`
    );
  let next;
  if (stage !== 'pre') {
    while (tags.includes(`v${core.join('.')}`)) core = raise(core, []);
    next = `v${core.join('.')}`;
  } else {
    const line = `v${core.join('.')}-pre.`;
    const numbers = tags
      .map((tag) => (tag.startsWith(line) ? Number(parseTag(tag)?.pre[1]) : 0))
      .filter(Number.isInteger);
    next = `${line}${Math.max(0, ...numbers) + 1}`;
  }
  const late = tooLate(next, published);
  if (late) throw new Error(`${late}: raise "version" in .github/release.json`);
  return next;
}

const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 1 << 28 }).trimEnd();
const lines = (text) => text.split('\n').filter(Boolean);
const changedPaths = (from, to) =>
  git('diff', '--name-only', '--no-renames', '-z', from, to).split('\0').filter(Boolean);

/** The pull requests merged to the first parent after `from`, oldest first, with whether each changed something shipped. */
function mergedSince(from, to) {
  return git('log', '--first-parent', '--reverse', '--format=%H%x1f%P%x1f%B%x1e', `${from}..${to}`)
    .split('\x1e')
    .map((record) => record.trim())
    .filter(Boolean)
    .map((record) => {
      const [sha, parents, message] = record.split('\x1f');
      const [subject, ...body] = message.split('\n');
      const number = /^Merge pull request #(\d+) from /.exec(subject)?.[1];
      const title = (number && body.find((line) => line.trim())?.trim()) || subject;
      return { title, message, number, shipped: changedPaths(parents.split(' ')[0], sha).some(ships) };
    });
}

/** How many changes the notes list. The list reaches the publish job in one environment variable, which holds 128 KiB. */
const LISTED = 100;

/** The release notes' list of what the merges since the last release changed, in the words of their titles. */
export function describeMerges(merges) {
  const groups = { breaking: 'Breaking', feat: 'New', fix: 'Fixed', other: 'Also changed' };
  const kinds = Object.keys(groups);
  const said = merges
    .map((merge) => ({ ...merge, ...describeChange(merge) }))
    .sort((a, b) => kinds.indexOf(a.kind) - kinds.indexOf(b.kind));
  const listed = said.slice(0, LISTED);
  const parts = kinds
    .map((kind) => [groups[kind], listed.filter((change) => change.kind === kind)])
    .filter(([, changes]) => changes.length)
    .map(([heading, changes]) => {
      // A bare @name in a release would call a person or a package's namesake: a zero-width space keeps it text.
      const items = changes.map(({ text, number }) => {
        const words = `${text[0].toUpperCase()}${text.slice(1)}`.replaceAll('@', '@\u200b');
        return `- ${words}${number ? ` (#${number})` : ''}`;
      });
      return [`### ${heading}`, '', ...items].join('\n');
    });
  if (said.length > LISTED) parts.push(`And ${said.length - LISTED} more.`);
  return parts.join('\n\n');
}

const refuse = (why) => {
  console.log(`::error::${why}`);
  process.exit(1);
};

async function plan(published) {
  const { EVENT_NAME, GITHUB_REF, REF_NAME, INPUT_TAG = '', GITHUB_RUN_NUMBER } = process.env;
  const tags = lines(git('tag', '--list')).filter(parseTag);
  const line = JSON.parse(readFileSync('.github/release.json', 'utf8'));
  const head = git('rev-parse', 'HEAD');
  // The newest published version a commit contains: what its release's changes are counted from.
  const lastBefore = (commit) => {
    const merged = new Set(lines(git('tag', '--merged', commit)));
    return newest(published.filter((tag) => merged.has(tag)).map(parseTag))?.tag;
  };

  const onMain = GITHUB_REF === 'refs/heads/main';
  let tag = EVENT_NAME === 'workflow_dispatch' ? INPUT_TAG : '';
  if (EVENT_NAME === 'push' && !onMain) tag = REF_NAME;
  if (EVENT_NAME === 'push' && onMain) {
    const last = lastBefore(head);
    // The first release of a later stage may change nothing but the stage: it is the last one before under a new name.
    const before = last && parseTag(last);
    const promoted = before && { preview: before.pre, stable: isPrerelease(before) }[line.stage];
    if (last && !promoted && !changedPaths(last, head).some(ships)) {
      console.log(`::notice::Nothing that goes into a release has changed since ${last}: nothing to publish.`);
      return { build: false, publish: false };
    }
    try {
      tag = nextTag(line, {
        published,
        tags,
        kindsSince: (since) =>
          mergedSince(since, head)
            .filter(({ shipped }) => shipped)
            .map((merge) => describeChange(merge).kind),
      });
    } catch (error) {
      refuse(error.message);
    }
  }
  if (!tag) {
    // A rehearsal: the workspace's own version with a rehearsal suffix, so the version stamp runs as it would.
    const version = `${(await workspaceVersion('native/core/Cargo.toml')).split('-')[0]}-rehearsal.${GITHUB_RUN_NUMBER}`;
    return { build: true, publish: false, version, sha: head };
  }

  const wanted = parseTag(tag);
  if (!wanted) refuse(`${tag} is not a version tag (vX.Y.Z, or vX.Y.Z-pre.N)`);
  if (!onMain) refuse(`only a run on main publishes: start this workflow by hand on main, with ${tag} as its tag`);
  if (!wanted.pre && line.stage === 'pre')
    refuse(`${tag} has no -pre.N, and .github/release.json says that Coy publishes pre-releases`);
  if (!isPrerelease(wanted) && line.stage !== 'stable')
    refuse(`${tag} is a stable version, and .github/release.json says that Coy publishes previews below 1.0.0`);
  const late = tooLate(tag, published);
  if (late) refuse(late);
  const isNew = !tags.includes(tag);
  const sha = isNew ? head : git('rev-parse', `refs/tags/${tag}^{commit}`);
  const previous = lastBefore(sha) ?? '';
  const changes = previous && describeMerges(mergedSince(previous, sha).filter(({ shipped }) => shipped));
  return {
    build: true,
    publish: true,
    tag,
    new_tag: isNew,
    prerelease: isPrerelease(wanted),
    version: tag.slice(1),
    sha,
    previous,
    changes,
  };
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const [publishedFile, tag] = process.argv.slice(2);
  const published = lines(readFileSync(publishedFile, 'utf8')).filter(parseTag);
  if (tag) {
    const late = tooLate(tag, published);
    if (late) refuse(late);
    process.exit(0);
  }
  const outputs = await plan(published);
  const text = Object.entries(outputs)
    .map(([key, value]) => {
      if (!String(value).includes('\n')) return `${key}=${value}\n`;
      const end = `end-${randomUUID()}`;
      return `${key}<<${end}\n${value}\n${end}\n`;
    })
    .join('');
  appendFileSync(process.env.GITHUB_OUTPUT, text);
  // The titles stay out of the log: anyone writes them, and a runner takes commands out of what a step prints (`##[…]`).
  for (const [key, value] of Object.entries(outputs)) if (key !== 'changes') console.log(`${key}=${value}`);
}
