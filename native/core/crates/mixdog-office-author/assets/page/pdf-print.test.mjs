import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';

const scripts = ['pdf-print.js', 'pdf-margins.js'].map(file => readFileSync(new URL(file, import.meta.url), 'utf8')).join('\n');
const sheet = { media: [], cssRules: [], ownerNode: {} };
const { boxRect, marginBox, folio, shares } = new Function('document', 'CSSImportRule', 'matchMedia', `${scripts}\nreturn {boxRect, marginBox, folio, shares}`)(
  { styleSheets: [sheet] }, class {}, media => ({ matches: media.trim() === 'print' })
);

function read(css, frame = false) {
  sheet.ownerNode.textContent = css;
  return marginBox(frame);
}

test('read print media in page specificity order without splitting strings or functions', async () => {
  const rules = await read(`@media screen { @page { @top-right { content: url(x) } } }
    @page :first { @top-right { content: none } }
    @media print { @page :right { @top-right { content: "a;}" counter(page, lower-roman) " / " counter(pages) } } }
    @page { /* @bottom-left { content: attr(foo) } */ @top-right { color: var(--ink); content: '\\41 '; } }`);
  assert.deepEqual(rules.map(r => r.selector), ['', ':right', ':first']);
  assert.deepEqual(rules[0].boxes[0].parts, ['A']);
  assert.deepEqual(rules[1].boxes[0].parts, ['a;}', {counter: 'page', style: 'lower-roman'}, ' / ', {counter: 'pages', style: 'decimal'}]);
  assert.deepEqual(rules[2].boxes[0].parts, []);
  assert.equal(await read('@page { @bottom-center { content: normal } }'), null);
});

test('a refusal names the page or the box and the unsupported function', async () => {
  for (const fn of ['element', 'string', 'attr', 'url', 'target-counter']) {
    await assert.rejects(read(`@page { @top-left { content: "a" ${fn}(title) } }`), new RegExp(`@top-left.*${fn}`));
  }
  await assert.rejects(read('@page cover { @bottom-left { content: "x" } }'), /cover.*@bottom-left/);
  await assert.rejects(read('@page { @bottom-center { content: counter(page) } }', true), /@bottom-center.*designed/);
});

test('all sixteen boxes tile the four margins, with corners separate', async () => {
  const names = ['top', 'bottom'].flatMap(side => ['left-corner', 'left', 'center', 'right', 'right-corner'].map(p => `@${side}-${p}`));
  names.push(...['left', 'right'].flatMap(side => ['top', 'middle', 'bottom'].map(p => `@${side}-${p}`)));
  const [rule] = await read(`@page { ${names.map(name => `${name} { content: "x" }`).join(' ')} }`);
  assert.deepEqual(rule.boxes.filter(b => b.parts).map(b => b.name), names);
  const pixels = new Set();
  for (const name of names) {
    const box = boxRect(name, 48, 60, {top: 7, right: 5, bottom: 8, left: 4});
    if (box.side) {
      const [from, size] = name.startsWith('@top') || name.startsWith('@bottom') ? ['left', 'width'] : ['top', 'height'];
      box[size] = shares([1, 1, 1], box.room)[box.at];
      box[from] = box.start + box.at * box[size];
    }
    for (let y = box.top; y < box.top + box.height; y++) for (let x = box.left; x < box.left + box.width; x++) {
      assert.ok(x < 4 || x >= 43 || y < 7 || y >= 52);
      assert.ok(!pixels.has(y * 48 + x));
      pixels.add(y * 48 + x);
    }
  }
  assert.equal(pixels.size, 48 * 60 - 39 * 45);
});

test('a side is shared by what its boxes hold, and the middle one stays in the middle', () => {
  const none = undefined;
  assert.deepEqual(shares([none, 40, none], 300), [0, 300, 0], 'a line under a lone title is as wide as the text below it');
  assert.deepEqual(shares([20, none, none], 300), [300, 0, 0]);
  assert.deepEqual(shares([0, none, none], 300), [300, 0, 0], 'an empty string is a box as well');
  assert.deepEqual(shares([50, none, 100], 300), [100, 0, 200]);
  assert.deepEqual(shares([10, 100, 25], 300), [50, 200, 50]);
  assert.deepEqual(shares([50, 100, none], 300), [75, 150, 75]);
});

test('the markers are outside the body and leave the first duplicate id for the author', () => {
  const { window } = new JSDOM(`<body style="position:relative"><a href="#a%20b">Jump</a><h1 id="a b">One</h1><h2 id="a b">Two</h2>
    <h3 id="30%">Three</h3><h2 hidden>Hidden</h2>${'<h2>Same</h2>'.repeat(297)}`, {url: 'https://example.org/'});
  const { document } = window;
  window.Element.prototype.checkVisibility = function () { return !this.hidden; };
  let markers;
  const attach = window.Element.prototype.attachShadow;
  window.Element.prototype.attachShadow = function (options) { return markers = attach.call(this, options); };
  const mark = new Function('document', 'location', 'getComputedStyle', `${scripts}\nreturn markHeadings`);
  mark(document, window.location, () => ({transform: 'none'}))(120);
  assert.equal(markers.host.parentNode, document.documentElement);
  assert.equal(markers.children.length, 300);
  assert.equal(markers.children[0].href, document.body.querySelector('a').href);
  assert.notEqual(markers.children[0].href, markers.children[1].href);
  assert.equal(markers.children[2].hash, '#30%25');
});


test('folio text gives both styled counters to the letter solver', () => {
  assert.equal(folio(4, 'lower-roman'), 'iv');
  assert.equal(folio(1994, 'upper-roman'), 'MCMXCIV');
  assert.equal(folio(27, 'lower-alpha'), 'aa');
  assert.equal(folio(9, 'decimal-leading-zero'), '09');
  assert.equal(folio(3, 'cjk-decimal'), null);
});

test('controls separate words and generated strings help solve the line', () => {
  const { window } = new JSDOM(`<body><p>Before<select><option>First</option></select>After<input value="Second">Last</p>
    <details><summary>Seen</summary>Hidden</details><div>상반기 8,150건.</div>`);
  const { document, Node } = window;
  const before = document.body.innerHTML;
  window.Element.prototype.checkVisibility = () => true;
  Object.defineProperty(document.body, 'innerText', {get: () => Array.from(document.querySelector('p').childNodes, n => n.data || '').join('')});
  const style = (node, pseudo) => ({
    counterReset: 'none', counterSet: 'none', counterIncrement: !pseudo && node.localName === 'div' ? 'item 1' : 'none',
    content: node.localName === 'div' && pseudo === '::before' ? '"분류 " counter(item)' : 'none',
  });
  const text = new Function('document', 'Node', 'getComputedStyle', `${scripts}\nreturn printText()`)(document, Node, style);
  assert.equal(text.shown, 'Before After Last');
  assert.ok(text.source.includes('분류 1상반기 8,150건.'));
  assert.equal(document.body.innerHTML, before);
});
