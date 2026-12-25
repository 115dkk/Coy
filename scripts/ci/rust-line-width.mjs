#!/usr/bin/env node
// rustfmt breaks a line that is too long where it can. Where it cannot, as in a long string, it leaves the whole statement around it as
// it was typed and says nothing: `cargo fmt --check` passes. So the programs Coy wrote itself have no line over the width of
// native/rustfmt.toml. A string goes on after a backslash at the end of a line. Tests are free: their JSON is no Rust to rustfmt anyway.
// Usage: node scripts/ci/rust-line-width.mjs
import { execFileSync } from 'node:child_process';
import { readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const FOLDERS = ['native/desktop/crates', 'native/phone/crates', 'native/coy-engine/crates', 'native/install'];

/** The lines of a program's source that are too long, by their numbers. The tests at its end are not looked at. */
export function tooLong(source, width) {
  const lines = source.replaceAll('\r\n', '\n').split('\n');
  const tests = lines.findIndex((line, at) => line === '#[cfg(test)]' && lines[at + 1]?.startsWith('mod '));
  return lines
    .slice(0, tests < 0 ? lines.length : tests)
    .map((line, at) => ({ line: at + 1, length: [...line].length, comment: line.trimStart().startsWith('//') }))
    .filter(({ length, comment }) => length > width && !comment)
    .map(({ line }) => line);
}

export const isTest = (path) => /(^|\/)(tests|benches|examples)\/|(^|[/_])tests?\.rs$/.test(path);

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const width = Number(/^max_width = (\d+)$/m.exec(readFileSync(join(ROOT, 'native/rustfmt.toml'), 'utf8'))[1]);
  const files = execFileSync('git', ['ls-files', '-z', '--', ...FOLDERS.map((folder) => `${folder}/*.rs`)], {
    cwd: ROOT,
  })
    .toString()
    .split('\0')
    .filter((path) => path && !isTest(path));
  const found = files.flatMap((path) =>
    tooLong(readFileSync(join(ROOT, path), 'utf8'), width).map((line) => `${path}:${line}`)
  );
  if (!files.length) throw new Error('no Rust was found to look at');
  if (found.length) {
    console.error(`over ${width} characters, so rustfmt leaves what stands around it alone:\n  ${found.join('\n  ')}`);
    process.exit(1);
  }
  console.log(`${files.length} files, no line over ${width} characters`);
}
