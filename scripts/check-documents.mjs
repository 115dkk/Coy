#!/usr/bin/env node
// Usage: node scripts/check-documents.mjs        (from anywhere inside the repository)
// The documents for readers (docs/ and the Markdown at the root). A merge that changes them alone starts no run on main
// (docs/adr/0014), so what can be wrong with them is found in the pull request, by the job `changes`:
//   - a link to a file or folder that git does not hold, or to a heading that its page does not have;
//   - a page in Korean (`x.ko.md`) whose headings no longer go with those of the English one, level by level.
// Links to other sites are not asked after: a server that is down says nothing about a document.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { posix, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const isDocument = (path) => /^(docs\/.+|[^/]+)\.md$/.test(path);

/** The text without code: fenced blocks and inline code hold no links and no headings. Lines keep their numbers. */
function prose(text) {
  let fence = null;
  return text
    .replaceAll('\r\n', '\n')
    .replace(/<!--[\s\S]*?-->/g, (comment) => comment.replace(/[^\n]/g, ''))
    .split('\n')
    .map((line) => {
      const [, mark] = /^\s*(`{3,}|~{3,})/.exec(line) ?? [];
      if (fence) {
        if (mark?.startsWith(fence)) fence = null;
        return '';
      }
      if (mark) fence = mark;
      return mark ? '' : line;
    });
}

const HEADING = /^(#{1,6})\s+(.*?)\s*#*$/;
const plain = (heading) => heading.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/<[^>]*>/g, '');
/** The anchor that GitHub gives a heading: small letters, blanks as hyphens, and no punctuation but `-` and `_`. */
export const anchorOf = (heading) =>
  plain(heading)
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\p{M}\p{Pc} -]/gu, '')
    .replaceAll(' ', '-');

/** The headings of a page: their levels, and every anchor that leads into it. */
function headingsOf(text) {
  const levels = [];
  const anchors = new Set();
  const seen = new Map();
  for (const line of prose(text)) {
    for (const [, id] of line.matchAll(/<a\s+(?:id|name)="([^"]+)"/g)) anchors.add(id);
    const [, marks, heading] = HEADING.exec(line) ?? [];
    if (!marks) continue;
    levels.push(marks.length);
    const anchor = anchorOf(heading);
    const times = seen.get(anchor) ?? 0;
    seen.set(anchor, times + 1);
    anchors.add(times ? `${anchor}-${times}` : anchor);
  }
  return { levels, anchors };
}

const LINKS = [
  /\]\(\s*<?([^\s)>]+)>?(?:\s+"[^"]*")?\s*\)/g,
  /^\s*\[[^\]]+\]:\s*<?([^\s>]+)>?/g,
  /\b(?:href|src)="([^"]+)"/g,
];
/** The targets in a page that lead to this repository, each with its line. */
export function localLinks(text) {
  return prose(text).flatMap((line, index) => {
    const spoken = line.replace(/(`+)(?:(?!\1).)+\1/g, '');
    return LINKS.flatMap((pattern) => [...spoken.matchAll(pattern)].map(([, target]) => target))
      .filter((target) => !/^([a-z][a-z0-9+.-]*:|\/\/)/i.test(target))
      .map((target) => ({ target, line: index + 1 }));
  });
}

/** What is wrong with the documents among `tracked`; `read` gives the text of a path. */
export function documentProblems(tracked, read) {
  const known = new Set(tracked);
  for (const path of tracked) {
    for (let folder = posix.dirname(path); folder !== '.'; folder = posix.dirname(folder)) known.add(folder);
  }
  const pages = new Map();
  const page = (path) => {
    if (!pages.has(path)) pages.set(path, headingsOf(read(path)));
    return pages.get(path);
  };
  const problems = [];
  for (const path of tracked.filter(isDocument)) {
    for (const { target, line } of localLinks(read(path))) {
      const [name, anchor] = target.split('#');
      const asked = name.replace(/\?.*$/, '');
      const file = asked
        ? posix
            .join(asked.startsWith('/') ? '' : posix.dirname(path), decodeURIComponent(asked))
            .replace(/^\/|\/$/g, '')
        : path;
      if (file !== '.' && !known.has(file)) problems.push(`${path}:${line}: ${target} leads to nothing that git holds`);
      else if (anchor && file.endsWith('.md') && !page(file).anchors.has(decodeURIComponent(anchor)))
        problems.push(`${path}:${line}: ${target}: ${file} has no such heading`);
    }
    const english = path.replace(/\.ko\.md$/, '.md');
    if (english === path) continue;
    if (!known.has(english)) problems.push(`${path}: there is no ${english}`);
    else if (page(path).levels.join() !== page(english).levels.join())
      problems.push(`${path}: its headings are not those of ${english}, level by level`);
  }
  return problems;
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const tracked = execFileSync('git', ['ls-files', '-z'], { cwd: root, maxBuffer: 1 << 28 })
    .toString('utf8')
    .split('\0')
    .filter(Boolean);
  const problems = documentProblems(tracked, (path) => readFileSync(resolve(root, path), 'utf8'));
  for (const problem of problems) console.error(problem);
  console.log(`${tracked.filter(isDocument).length} documents, ${problems.length} problems`);
  process.exitCode = problems.length ? 1 : 0;
}
