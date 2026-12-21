// Run from the checkout to map (which need not be the checkout holding this script).
import { execFileSync } from 'node:child_process';
import { lstatSync, readFileSync, writeFileSync } from 'node:fs';


const mode = process.argv[2];
if (!['--check', '--write'].includes(mode) || process.argv.length !== 3) {
  throw new Error('Usage: node scripts/brand/apply.mjs --check|--write');
}
const { exclude, env, literals } = JSON.parse(readFileSync(new URL('identities.json', import.meta.url)));
// Only ** (directories) and * (part of a filename); match dotfiles too.
const ignored = exclude.map(({ glob }) => {
  const pattern = glob.split('/').map((part, i, parts) => {
    if (part === '**') return i === parts.length - 1 ? '.*' : '(?:[^/]+/)*';
    return part.replaceAll('.', '\\.').replaceAll('*', '[^/]*') + (i < parts.length - 1 ? '/' : '');
  }).join('');
  return new RegExp(`^${pattern}$`);
});
const rules = literals.map(({ pattern, to }) => [new RegExp(pattern, 'g'), to]);
// A name also starts right after an escaped newline, return or tab (`\n`, as in JSON strings and string literals).
const names = /(?:(?<![A-Za-z0-9_])|(?<=\\[nrt]))MIXDOG_[A-Za-z0-9_]*(?![A-Za-z0-9_])/g;
const files = execFileSync('git', ['ls-files', '-z'], { encoding: 'utf8', maxBuffer: 64 << 20 });
for (const file of files.split('\0')) {
  if (!file || ignored.some((rule) => rule.test(file))) continue;
  if (!lstatSync(file, { throwIfNoEntry: false })?.isFile()) continue;
  const bytes = readFileSync(file);
  if (bytes.includes(0)) continue;
  if (!bytes.includes('MIXDOG') && !bytes.includes('mixdog')) continue;
  const text = bytes.toString();
  if (!bytes.equals(Buffer.from(text))) throw new Error(`Not UTF-8: ${file}`);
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
    for (const [rule, to] of rules) {
      result = result.replace(rule, (match) => {
        problem(match);
        return to;
      });
    }
    lines[index] = result;
  }
  const mapped = lines.join('\n');
  if (mode === '--write' && mapped !== text) writeFileSync(file, mapped);
}
