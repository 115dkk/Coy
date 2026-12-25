import assert from 'node:assert/strict';
import test from 'node:test';
import { Emulator, patience, tappable } from './emulator.mjs';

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

test('a button is found by its name, also where another one lies over its edge', () => {
  // As Android gives the page of the files.
  const row = node([21, 273, 1057, 476], { node: '0.1.4', takesTaps: true });
  const button = node([805, 294, 921, 420], { node: '0.1.4.2', takesTaps: true });
  const name = node([805, 294, 931, 420], { node: '0.1.4.2.0', says: '재개, recording.wav' });
  const more = node([921, 294, 1047, 420], { node: '0.1.4.3', takesTaps: true });
  assert.equal(tappable([row, button, name, more], name), button);
  const words = node([132, 299, 408, 360], { node: '0.1.4.0', text: 'recording.wav' });
  assert.equal(tappable([row, words, button, name, more], words), row);
});

const card = (about) => [
  node([0, 0, 1080, 2400], { text: '컴퓨터 연결' }),
  node([130, 1040, 760, 1110], { app: 'android', text: `${about} isn't responding` }),
  node([280, 1190, 470, 1230], { app: 'android', text: 'Close app' }),
  node([280, 1316, 362, 1360], { app: 'android', text: 'Wait' }),
];

test('a part of the phone that does not respond is given time, and Coy is not', () => {
  assert.equal(patience(card('System UI')).text, 'Wait');
  assert.equal(patience(card('Coy')), undefined);
  assert.equal(patience([node([0, 0, 9, 9], { text: 'Wait' }), node([0, 0, 9, 9])]), undefined);
});

test('what lies under such a card is seen once the card has been answered', async () => {
  const phone = new Emulator({});
  let nodes = card('System UI');
  const taps = [];
  phone.look = async () => nodes;
  phone.ask = async (what) => {
    taps.push(what);
    nodes = [nodes[0]];
  };
  const seen = await phone.see('컴퓨터 연결');
  assert.equal(seen.words, '컴퓨터 연결');
  assert.deepEqual(taps, [{ do: 'tap', x: 321, y: 1338 }]);
});

test('the network that everything goes over is told from the others that are there', async () => {
  const phone = new Emulator({});
  const agent = (id, way) =>
    `    NetworkAgentInfo{network{${id}}  handle{1}  ni{X CONNECTED}  nc{[ Transports: ${way} Capabilities: INTERNET ]}}`;
  let active = 101;
  phone.shell = async () =>
    `Active default network: ${active}\n\nCurrent Networks:\n${agent(100, 'WIFI')}\n${agent(101, 'CELLULAR')}`;
  assert.equal(await phone.way(), 'CELLULAR');
  active = 100;
  assert.equal(await phone.way(), 'WIFI');
  active = 'none';
  assert.equal(await phone.way(), undefined);
  phone.shell = async () =>
    'Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/block/dm-5 6000000 1000000 5000000 17% /data';
  assert.equal(await phone.room(), 5_000_000 * 1024);
});

test('a button that slides in with its page is pressed where it comes to rest', async () => {
  const phone = new Emulator({});
  // Where it is each time it is looked at. The finger came down on what stands beside it at the first of these.
  const left = [400, 160, 160, 60, 10, 0];
  const taps = [];
  phone.look = async () => {
    const x = left.length > 1 ? left.shift() : left[0];
    return [node([800 + x, 440, 940 + x, 550], { text: '재개', takesTaps: true })];
  };
  phone.ask = async (what) => taps.push(what);
  assert.equal(await phone.tap('재개'), '재개');
  assert.deepEqual(taps, [{ do: 'tap', x: 870, y: 495 }]);
});

test('typing begins anew when the screen has changed since the look', async () => {
  const field = { node: '0.1.1', takesText: true };
  const asked = [];
  const phone = (answers) =>
    Object.assign(Object.create(Emulator.prototype), {
      look: async () => [{ node: '0', takesText: false }, field],
      ask: async (what) => {
        asked.push(what);
        const answer = answers.shift();
        if (answer instanceof Error) throw answer;
        return answer;
      },
    });
  await phone([new Error('ArrayIndexOutOfBoundsException: length=1; index=1'), { done: false }, { done: true }]).type(
    '안녕'
  );
  assert.deepEqual(asked, Array(3).fill({ do: 'type', node: field.node, text: '안녕' }));
  await assert.rejects(phone([{ done: false }]).type('안녕', { seconds: 0 }), /did not take the text/);
});
