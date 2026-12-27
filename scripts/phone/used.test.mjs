import assert from 'node:assert/strict';
import { test } from 'node:test';
import { check, compare, exported } from './used.mjs';

const LIBRARY = `
#[uniffi::export]
pub fn alone() -> String {}

/// Nobody's.
pub fn inner() {}

#[uniffi::export(async_runtime = "tokio")]
impl Connection {
    /// Said.
    pub async fn set_model(&self) {
    }
    fn hidden(&self) {}
    pub fn close(&self) {}
}

impl Connection {
    pub fn not_told(&self) {}
}
`;

test('the functions that the library hands to the app are found', () => {
  assert.deepEqual(exported(LIBRARY), ['alone', 'set_model', 'close']);
});

test('one that nobody asks for is told, and a reason that no longer holds as well', () => {
  const app = 'connection.setModel(ref)\nval close = connection::close\n// alone in the world';
  assert.deepEqual(compare(['alone', 'set_model', 'close'], app, {}), { unused: ['alone'], needless: [] });
  assert.deepEqual(compare(['alone', 'close'], app, { alone: 'why', close: 'why', gone: 'why' }), {
    unused: [],
    needless: ['close', 'gone'],
  });
});

test('the app uses all that the library can do', () => {
  assert.deepEqual(check(), { unused: [], needless: [] });
});
