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
  const names = ['alone', 'set_model', 'close'];
  assert.deepEqual(compare(names, app, [], {}), { unused: ['alone'], needless: [] });
  const without = { alone: 'why', close: 'why', gone: 'why' };
  assert.deepEqual(compare(names, app, [], without), { unused: [], needless: ['close', 'gone'] });
});

const LAYER = `
class Cores {
    /** Speaks of setModel(x) alone. */
    suspend fun choose(ref: SessionRef) = asking { connection(ref.computer).setModel(ref.session) }

    fun follow(ref: SessionRef) {
        opens(ref)
    }

    private fun opens(ref: SessionRef) = connection(ref.computer).openConversation(ref.session)
}
`;

test('a function of the layer over the library is no screen', () => {
  const names = ['set_model', 'open_conversation'];
  assert.deepEqual(compare(names, 'app.cores.follow(ref)', [LAYER], {}).unused, ['set_model']);
  assert.deepEqual(compare(names, 'app.cores.follow(ref)\napp.cores.choose(ref)', [LAYER], {}).unused, []);
});

test('the app uses all that the library can do', () => {
  assert.deepEqual(check(), { unused: [], needless: [] });
  assert.ok(check({}).unused.includes('core'), 'what has no reason is told');
});
