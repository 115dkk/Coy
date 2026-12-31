import assert from 'node:assert/strict';
import test from 'node:test';

import { anchorOf, documentProblems, localLinks } from './check-documents.mjs';

const problems = (files) => documentProblems(Object.keys(files), (path) => files[path]);

test('a link has to lead to a file, a folder or a heading that is there', () => {
  const files = {
    'README.md': [
      '# Coy',
      '[page](docs/page.md), [part](docs/page.md#a-part--of-it), [folder](docs/), [here](#coy), <img src="docs/a.png">',
      '[site](https://example.com/none), [mail](mailto:a@example.com), `[code](none.md)`',
      '```md',
      '[shown](none.md)',
      '```',
      '<!-- [taken out](none.md) -->',
    ].join('\n'),
    'docs/page.md': '# Page\n\n## A part & of it\n\n[up](../README.md) [root](/README.md)\n[code](../src/a%20b.rs)\n',
    'docs/a.png': '',
    'src/a b.rs': '',
    // Not one of the documents for readers.
    'src/rules/a.md': '[none](none.md)',
  };
  assert.deepEqual(problems(files), []);
  assert.deepEqual(
    problems({ ...files, 'docs/more.md': '# More\n\n[a](gone.md)\n[b](page.md#gone)\n[c]: ../src/gone\n' }),
    [
      'docs/more.md:3: gone.md leads to nothing that git holds',
      'docs/more.md:4: page.md#gone: docs/page.md has no such heading',
      'docs/more.md:5: ../src/gone leads to nothing that git holds',
    ]
  );
});

test('a page in Korean has the headings of the English one, level by level', () => {
  const english = '# What\n\n## One\n\n## Two\n';
  assert.deepEqual(problems({ 'docs/a.md': english, 'docs/a.ko.md': '# 무엇\n\n## 하나\n\n## 둘\n' }), []);
  assert.deepEqual(problems({ 'docs/a.md': english, 'docs/a.ko.md': '# 무엇\n\n## 하나\n' }), [
    'docs/a.ko.md: its headings are not those of docs/a.md, level by level',
  ]);
  assert.deepEqual(problems({ 'docs/a.ko.md': '# 무엇\n' }), ['docs/a.ko.md: there is no docs/a.md']);
});

test('anchors are those that GitHub gives', () => {
  assert.equal(anchorOf('Are we GUI yet?'), 'are-we-gui-yet');
  assert.equal(anchorOf('The gate, `ci.yml`'), 'the-gate-ciyml');
  assert.equal(anchorOf('러스트 GUI는 언제 되나요?'), '러스트-gui는-언제-되나요');
  assert.equal(anchorOf('[A link](x.md) and snake_case'), 'a-link-and-snake_case');
  assert.deepEqual(problems({ 'a.md': '# Same\n\n# Same\n\n[second](#same-1)\n' }), []);
});

test('links stand with their lines, and other sites are left out', () => {
  assert.deepEqual(localLinks('one\n\n[a](b.md "title") [c](//host/x)\n<a href="d.md">d</a>'), [
    { target: 'b.md', line: 3 },
    { target: 'd.md', line: 4 },
  ]);
});
