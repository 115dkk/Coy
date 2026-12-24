import assert from 'node:assert/strict';
import test from 'node:test';
import { isTest, tooLong } from './rust-line-width.mjs';

test('a line over the width is told by its number, and characters are counted, not bytes', () => {
  const source = ['fn a() {}', `const A: &str = "${'x'.repeat(20)}";`, `const B: &str = "${'가'.repeat(3)}";`].join('\n');
  assert.deepEqual(tooLong(source, 24), [2]);
});

test('comments and the tests at the end of a file are left alone', () => {
  const long = 'x'.repeat(30);
  assert.deepEqual(tooLong(`/// ${long}\n#[cfg(test)]\nmod tests {\n    // ${long}\n    ${long}\n}\n`, 20), []);
  assert.deepEqual(tooLong(`#[cfg(test)]\nuse a;\n${long}\r\n`, 20), [3], 'a line for tests alone does not end the program');
});

test('files of tests are known by their names', () => {
  for (const path of ['a/tests/feeds.rs', 'a/src/tests.rs', 'a/src/upload_tests.rs']) assert.ok(isTest(path), path);
  for (const path of ['a/src/main.rs', 'a/src/latest.rs']) assert.ok(!isTest(path), path);
});
