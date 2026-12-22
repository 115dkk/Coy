import { readFileSync } from 'node:fs';
import { isAbsolute, join, relative, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

import { devTestSources } from './core-select.mjs';

const programs = { coyd: 'mixdog-cli', coy: 'mixdog-entry', 'coy-askpass': 'mixdog-askpass' };

/** The files a cargo dep-info names (the first rule; `\ ` is a space inside a path). */
function parseDepInfo(text) {
  const rule = text.replace(/\\\r?\n/g, ' ').split(/\r?\n/)[0] ?? '';
  const colon = rule.indexOf(': ');
  if (colon < 0) return [];
  const body = rule.slice(colon + 2);
  const files = [];
  let current = '';
  for (let index = 0; index < body.length; index += 1) {
    const char = body[index];
    if (char === '\\' && body[index + 1] === ' ') {
      current += ' ';
      index += 1;
    } else if (char === ' ') {
      if (current) files.push(current);
      current = '';
    } else {
      current += char;
    }
  }
  if (current) files.push(current);
  return files;
}

export function devStoreProblem(root, names, read, devTestSource = devTestSources({ root })) {
  for (const name of names) {
    const files = parseDepInfo(read(name));
    if (files.some((file) => !isAbsolute(file))) return `${name}: relative path in Cargo dep-info`;
    const paths = files.map((file) => relative(root, file).split(sep).join('/'));
    if (!paths.includes(`native/core/crates/${programs[name]}/src/main.rs`))
      return `${name}: missing main source in Cargo dep-info`;
    const compiled = paths.find(devTestSource);
    if (compiled) return `${name} reads ${compiled}, whose contents are not in the dev key`;
  }
  return null;
}

if (import.meta.url === pathToFileURL(process.argv[1] || '').href) {
  const target = process.env.CARGO_TARGET_DIR || 'native/core/target';
  const names = process.argv[2] === 'dev-controls' ? Object.keys(programs) : ['coyd'];
  const problem = devStoreProblem(process.cwd(), names, (name) =>
    readFileSync(join(target, 'debug', `${name}.d`), 'utf8')
  );
  if (problem) console.error(`::warning::Not caching dev programs: ${problem}`);
  console.log(`cacheable=${!problem}`);
}
