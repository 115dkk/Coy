// How check-update-keeps.mjs compares what two cores tell of one home.
import { compareVersions, parseTag } from '../ci/release-plan.mjs';

/** The first version whose homes every later one opens. */
const FIRST = 'v0.1.0';

/** The releases whose homes are tried: the newest one, from which most people come, and the first one, for whoever has left some out. */
export function toOpen(tags) {
  const versions = tags
    .map((tag) => parseTag(tag))
    .filter(Boolean)
    .sort(compareVersions);
  const first = versions.filter(({ tag }) => tag === FIRST);
  return [...new Set([...versions.slice(-1), ...first].map(({ tag }) => tag))];
}

/**
 * These move with the use of a home, name the program that is asked, or say whether there is a newer one than that. The room that things
 * take on the disk is measured, and nobody's own. A `ledgerToken` tells a reader of the usage when to read it again: the core works it out
 * after its first answer, so whether an agent has one depends on how soon the list was asked for.
 */
const MOVES =
  /^\/storage\/getStorageSummary(\/|$)|\/(activityAt|cache\/touchedAt|currentVersion|idleSince|lastCheckedAt|lastMessagePreview|latestVersion|ledgerToken|messageCount|newsEndedAt|promptHistoryList|updateAvailable|updatedAt)$/;

/** The core lays out the files that it ships in a folder named after what is in them: with a file that changes, all of them move. */
const place = (value) =>
  typeof value === 'string' ? value.replace(/([\\/]shipped[\\/])[0-9a-f]{64}(?=[\\/])/g, '$1*') : value;

/**
 * Things that each have an id, a key or a name are compared by it: the lists stand in the order of the last use, or of their names. The
 * instructions have an id within their group, and a version may read them in another order.
 */
const NAMES = [
  ({ id }) => id,
  ({ key }) => key,
  ({ name }) => name,
  ({ group, id }) => group && id && `${group}/${id}`,
];
const byId = (value) => {
  if (!Array.isArray(value) || !value.length || !value.every((one) => one && typeof one === 'object')) return value;
  const own = NAMES.find(
    (own) => new Set(value.map(own).filter((name) => typeof name === 'string')).size === value.length
  );
  return own ? Object.fromEntries(value.map((one) => [own(one), one])) : value;
};

/**
 * What of a thing is Coy's own wording. It is another one in a new version, and that takes nothing from anybody: the text of an instruction
 * as it is shipped, and how a skill that comes with Coy is described. A text that the person has changed is theirs, and is compared.
 */
function wording(was, is) {
  if (typeof was.defaultBody !== 'string') return /^builtin:/.test(was.key) ? ['description', 'whenToUse'] : [];
  const untouched = was.body === was.defaultBody && is.body === is.defaultBody;
  return untouched ? ['body', 'defaultBody', 'revision'] : ['defaultBody'];
}

/**
 * What `was` has and `is` has not, or has another way: `{ path, was, is }` for each. What `is` has besides is no loss, also where it is
 * counted, and a `null` that is not told any more is none either.
 */
export function lost(was, is, path = '') {
  if (MOVES.test(path) || (path.endsWith('/count') && is > was)) return [];
  if (was === null || typeof was !== 'object')
    return place(was) === place(is) || (was === null && is === undefined) ? [] : [{ path, was, is }];
  if (is === null || typeof is !== 'object' || Array.isArray(was) !== Array.isArray(is)) return [{ path, was, is }];
  const [a, b] = [byId(was), byId(is)];
  // What is gone from things with an id is told of each.
  if (Array.isArray(was) && was.length > is.length && (Array.isArray(a) || Array.isArray(b)))
    return [{ path, was, is }];
  const own = wording(was, is);
  return Object.keys(a)
    .filter((key) => !own.includes(key))
    .flatMap((key) => lost(a[key], b[key], `${path}/${key}`));
}

/**
 * The changes of scripts/update-changes.json that are meant for a home of `version`: each names the last version before it (`after`), the
 * path, in which `*` stands for one step, and why. For a home of a later version it is none any more.
 */
export function changesFor(changes, version) {
  const of = (text) => {
    const parsed = parseTag(`v${text}`);
    if (!parsed) throw new Error(`update-changes.json: ${text} is no version`);
    return parsed;
  };
  return changes
    .filter(({ after, path, why }) => {
      if (!path?.startsWith('/') || !why)
        throw new Error('update-changes.json: a change needs "after", "path" and "why"');
      return compareVersions(of(version), of(after)) <= 0;
    })
    .map(({ path }) => {
      const steps = path
        .split('/')
        .map((step) => (step === '*' ? '[^/]+' : step.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
      return new RegExp(`^${steps.join('/')}(/|$)`);
    });
}
