import assert from 'node:assert/strict';
import test from 'node:test';
import { tappable } from './emulator.mjs';

const node = (box, more = {}) => ({ app: 'coy', takesTaps: false, box, ...more });

test('a finger goes to the smallest thing around the words that takes taps', () => {
  const words = node([10, 10, 50, 20]);
  const button = node([0, 0, 60, 30], { takesTaps: true });
  const card = node([0, 0, 300, 200], { takesTaps: true });
  const other = node([5, 5, 55, 25], { takesTaps: true, app: 'system' });
  assert.equal(tappable([card, button, other, words], words), button);
  assert.equal(tappable([words], words), words, 'or to the words themselves');
  const itself = node([10, 10, 50, 20], { takesTaps: true });
  assert.equal(tappable([card, itself], itself), itself);
});
