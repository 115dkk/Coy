// Resolve a runtime manifest release and ensure its draft belongs to the requested commit.
import { execFileSync } from 'node:child_process';

/** @returns {{state: 'none'|'draft'|'public', release?: object}} */
export function releaseState(releases, tag) {
  const found = releases.filter((release) => release.tag_name === tag);
  if (found.length > 1) throw new Error(`${found.length} releases carry the tag ${tag}: refusing to pick one`);
  if (found.length === 0) return { state: 'none' };
  return { state: found[0].draft ? 'draft' : 'public', release: found[0] };
}

const gh = (args) =>
  execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
export const listReleases = (repo) =>
  JSON.parse(gh(['api', '--paginate', '--slurp', `repos/${repo}/releases?per_page=100`])).flat();

/** Resume a matching release, replace a stale draft, but never overwrite a public release. */
export function stageDraft(releases, tag, ref) {
  const { state, release } = releaseState(releases, tag);
  if (state === 'none') return { action: 'create' };
  if (release.target_commitish === ref) return { action: 'resume', id: release.id };
  if (state === 'draft') return { action: 'replace', id: release.id };
  throw new Error(
    `the public release ${release.id} of ${tag} targets ${release.target_commitish}, not ${ref}: it is not resumed`
  );
}

export function ensureDraft(repo, tag, ref, releases = listReleases(repo)) {
  const decision = stageDraft(releases, tag, ref);
  if (decision.action === 'replace') gh(['api', '--method', 'DELETE', `repos/${repo}/releases/${decision.id}`]);
  return decision.action === 'resume'
    ? decision.id
    : JSON.parse(
        gh([
          'api',
          '--method',
          'POST',
          `repos/${repo}/releases`,
          '-f',
          `tag_name=${tag}`,
          '-f',
          `target_commitish=${ref}`,
          '-F',
          'draft=true',
          '-F',
          'prerelease=false',
        ])
      ).id;
}
