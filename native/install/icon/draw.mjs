#!/usr/bin/env node
// Draws coy.ico from the shapes of coy.svg, which are the phone's mark (native/phone, icon_mark.xml) on its ground. Windows takes no SVG.
// Usage: node native/install/icon/draw.mjs
import { writeFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

/** What Windows asks for between 100 % and 400 %: the title bar, the lists, the taskbar, the desktop. */
const SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const GROUND = [0x18, 0x18, 0x1b];
const MARK = [0x5b, 0xb0, 0xff];
/** The part of the drawing that is shown, in its own units. */
const [LEFT, TOP, SIDE, CORNER] = [24, 24, 60, 13];
const STROKE = 3.4;
const [ENDS_AT_X, FIRST_Y, LAST_Y] = [65.38, 41.36, 66.64];

const onGround = (x, y) => {
  const beyond = (at, from) => Math.max(from + CORNER - at, at - (from + SIDE - CORNER), 0);
  return Math.hypot(beyond(x, LEFT), beyond(y, TOP)) <= CORNER;
};
/** On the open ring, on one of its round ends, or on the dot between them. */
const onMark = (x, y) => {
  const opening = Math.atan2(LAST_Y - 54, ENDS_AT_X - 54);
  const onRing = Math.abs(Math.hypot(x - 54, y - 54) - 17) <= STROKE && Math.abs(Math.atan2(y - 54, x - 54)) >= opening;
  const near = (cx, cy, radius) => Math.hypot(x - cx, y - cy) <= radius;
  return onRing || near(ENDS_AT_X, FIRST_Y, STROKE) || near(ENDS_AT_X, LAST_Y, STROKE) || near(65.9, 54, 4.25);
};

/** RGBA. Each pixel is looked at in 16 by 16 places. */
function draw(size) {
  const pixels = Buffer.alloc(size * size * 4);
  const places = 16;
  for (let row = 0; row < size; row++) {
    for (let column = 0; column < size; column++) {
      let [ground, mark] = [0, 0];
      for (let place = 0; place < places * places; place++) {
        const x = LEFT + ((column + ((place % places) + 0.5) / places) * SIDE) / size;
        const y = TOP + ((row + (Math.floor(place / places) + 0.5) / places) * SIDE) / size;
        if (onMark(x, y)) mark++;
        else if (onGround(x, y)) ground++;
      }
      const seen = ground + mark;
      const color = (index) => (seen ? Math.round((GROUND[index] * ground + MARK[index] * mark) / seen) : 0);
      pixels.set([color(0), color(1), color(2), Math.round((seen * 255) / places ** 2)], (row * size + column) * 4);
    }
  }
  return pixels;
}

const CRC = Array.from({ length: 256 }, (_, byte) => {
  let rest = byte;
  for (let bit = 0; bit < 8; bit++) rest = rest & 1 ? 0xedb88320 ^ (rest >>> 1) : rest >>> 1;
  return rest >>> 0;
});
const crc = (bytes) => (bytes.reduce((sum, byte) => CRC[(sum ^ byte) & 255] ^ (sum >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;

function png(size) {
  const part = (name, data) => {
    const named = Buffer.concat([Buffer.from(name, 'latin1'), data]);
    const [length, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc(named));
    return Buffer.concat([length, named, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header.set([8, 6], 8);
  const pixels = draw(size);
  const rows = Array.from({ length: size }, (_, row) => [Buffer.of(0), pixels.subarray(row * size * 4, (row + 1) * size * 4)]);
  const data = deflateSync(Buffer.concat(rows.flat()), { level: 9 });
  const signature = Buffer.of(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a);
  return Buffer.concat([signature, part('IHDR', header), part('IDAT', data), part('IEND', Buffer.alloc(0))]);
}

function ico() {
  const pictures = SIZES.map(png);
  const head = Buffer.alloc(6 + 16 * SIZES.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(SIZES.length, 4);
  let at = head.length;
  pictures.forEach((picture, index) => {
    const entry = 6 + 16 * index;
    // 256 is written as 0.
    head.set([SIZES[index] & 255, SIZES[index] & 255], entry);
    head.writeUInt16LE(1, entry + 4);
    head.writeUInt16LE(32, entry + 6);
    head.writeUInt32LE(picture.length, entry + 8);
    head.writeUInt32LE(at, entry + 12);
    at += picture.length;
  });
  return Buffer.concat([head, ...pictures]);
}

writeFileSync(new URL('coy.ico', import.meta.url), ico());
