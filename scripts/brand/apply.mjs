// Run from the checkout to map (which need not be the checkout holding this script).
import { execFileSync } from 'node:child_process';
import { lstatSync, readFileSync, writeFileSync } from 'node:fs';


const mode = process.argv[2];
if (!['--check', '--write'].includes(mode) || process.argv.length !== 3) {
  throw new Error('Usage: node scripts/brand/apply.mjs --check|--write');
}
const { exclude, env, literals } = JSON.parse(readFileSync(new URL('identities.json', import.meta.url)));
// Only ** (directories) and * (part of a filename); match dotfiles too.
const matcher = ({ glob }) => {
  const pattern = glob.split('/').map((part, i, parts) => {
    if (part === '**') return i === parts.length - 1 ? '.*' : '(?:[^/]+/)*';
    return part.replaceAll('.', '\\.').replaceAll('*', '[^/]*') + (i < parts.length - 1 ? '/' : '');
  }).join('');
  return new RegExp(`^${pattern}$`);
};
const ignored = exclude.map(matcher);
// `comments: false`: a line that is only a comment stays, for it may speak of the program Coy comes from. `exclude`: more
// files the rule leaves alone.
const rules = literals.map(({ pattern, to, comments = true, exclude: except = [] }) => {
  return { pattern: new RegExp(pattern, 'g'), to, comments, except: except.map(matcher) };
});
// How such a line begins, by the kind of file. In any other kind every line is text.
const COMMENTS = [
  [/\.(?:rs|[cm]?[jt]sx?|c|h|cpp|swift)$/, /^\s*(?:\/\/|\/\*|\*(?:[\s/]|$))/],
  [/(?:\.(?:sh|py|toml|ya?ml|ps1)|(?:^|\/)\.gitignore)$/, /^\s*#/],
];
// A name also starts right after an escaped newline, return or tab (`\n`, as in JSON strings and string literals).
const names = /(?:(?<![A-Za-z0-9_])|(?<=\\[nrt]))MIXDOG_[A-Za-z0-9_]*(?![A-Za-z0-9_])/g;
const files = execFileSync('git', ['ls-files', '-z'], { encoding: 'utf8', maxBuffer: 64 << 20 });
for (const file of files.split('\0')) {
  if (!file || ignored.some((rule) => rule.test(file))) continue;
  if (!lstatSync(file, { throwIfNoEntry: false })?.isFile()) continue;
  const bytes = readFileSync(file);
  if (bytes.includes(0)) continue;
  if (!['MIXDOG', 'mixdog', 'Mixdog'].some((name) => bytes.includes(name))) continue;
  const text = bytes.toString();
  if (!bytes.equals(Buffer.from(text))) throw new Error(`Not UTF-8: ${file}`);
  const mine = rules.filter(({ except }) => !except.some((rule) => rule.test(file)));
  const comment = COMMENTS.find(([kind]) => kind.test(file))?.[1];
  let skip = false;
  const lines = text.split('\n');
  for (const [index, line] of lines.entries()) {
    const keep = skip || line.includes('brand-keep');
    skip = /^\s*(?:\/\/|#|--|;|\/\*|<!--)\s*brand-keep-next-line:/.test(line);
    if (keep) continue;
    function problem(match) {
      if (mode === '--check') {
        console.error(`${file}:${index + 1}: ${match}`);
        process.exitCode = 1;
      }
    }
    let result = line.replace(names, (name) => {
      if (env[name]?.to !== null) problem(name);
      return env[name]?.to ?? name;
    });
    for (const { pattern, to, comments } of mine) {
      if (!comments && comment?.test(line)) continue;
      result = result.replace(pattern, (match) => {
        problem(match);
        return to;
      });
    }
    lines[index] = result;
  }
  const mapped = lines.join('\n');
  if (mode === '--write' && mapped !== text) writeFileSync(file, mapped);
}
