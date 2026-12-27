import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import {
  BUILDS,
  checkTexts,
  classify,
  describeCrate,
  describePackages,
  listedCrates,
  matchesTarget,
  mitNoticeKey,
  parseOptions,
  renderNotice,
  textsBeside,
} from './rust-crates-notice.mjs';

const MIT_BODY = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND.`;
const APACHE = 'Apache License\nVersion 2.0, January 2004\n\nCopyright [yyyy] [name of copyright owner]\n';
const BSD =
  'Copyright (c) 2016 Dropbox, Inc.\n\nRedistribution and use in source and binary forms, with or without modification.\n' +
  'Redistributions in binary form must reproduce the above copyright notice.\n' +
  'Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products.';

const GPL = 'GNU GENERAL PUBLIC LICENSE\nVersion 2, June 1991\n';

function crateDir(files) {
  const dir = mkdtempSync(join(tmpdir(), 'rust-notice-'));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(join(dir, ...path.split('/').slice(0, -1)), { recursive: true });
    writeFileSync(join(dir, ...path.split('/')), text);
  }
  return dir;
}

test('--set defaults to core and works with --check in either order', () => {
  assert.deepEqual(parseOptions([]), { set: 'core', check: false });
  assert.deepEqual(parseOptions(['--check']), { set: 'core', check: true });
  assert.deepEqual(parseOptions(['--set', 'core']), { set: 'core', check: false });
  assert.deepEqual(parseOptions(['--set', 'desktop']), { set: 'desktop', check: false });
  assert.deepEqual(parseOptions(['--check', '--set', 'desktop']), { set: 'desktop', check: true });
  assert.deepEqual(parseOptions(['--set', 'desktop', '--check']), { set: 'desktop', check: true });
  assert.throws(() => parseOptions(['--set', 'mobile']), /unknown --set value "mobile"/);
  assert.throws(() => parseOptions(['--set']), /--set/);
});

test('the desktop header names the shipped programs, lockfile and targets', () => {
  const [header] = renderNotice([], 'desktop').split('## Crates');
  assert.match(header, /coy-desktop, coy-spike-ime, coy-spike-frames, coy-frame-producer/);
  assert.match(header, /native\/desktop\/Cargo\.lock/);
  assert.match(header, /x86_64-pc-windows-msvc/);
  assert.match(header, /x86_64-unknown-linux-gnu/);
  assert.doesNotMatch(header, /mixdog|native\/core/i);
  assert.equal(renderNotice([]), renderNotice([], 'core'));
});

test('the engine header names its program, lockfile and targets, and where the source of its Mozilla crates is', () => {
  const [header] = renderNotice([], 'engine').split('## Crates');
  assert.match(header, /^Rust crates linked into coy-engine and coy-gecko, which the core runs/);
  assert.match(header, /native\/coy-engine\/Cargo\.lock/);
  assert.match(header, /x86_64-pc-windows-msvc\) and Linux/);
  assert.match(header, /Mozilla Public License 2\.0[\s\S]*https:\/\/crates\.io\/crates\/<name>\/<version>/);
  // The licence asks for the source of what was changed, and that is not on crates.io.
  const copies = readdirSync(new URL('../native/coy-engine/vendor/', import.meta.url), { withFileTypes: true });
  const changed = copies.filter((entry) => entry.isDirectory()).map(({ name }) => name);
  assert.ok(changed.length > 0);
  for (const name of changed) assert.ok(header.includes(`native/coy-engine/vendor/${name}`), name);
});

test('the phone header names its library, lockfile and targets, and no other notice covers Android', () => {
  const [header] = renderNotice([], 'phone').split('## Crates');
  assert.match(header, /libcoy_phone\.so/);
  assert.match(header, /native\/phone\/Cargo\.lock/);
  assert.match(header, /aarch64-linux-android and x86_64-linux-android/);
  assert.ok(BUILDS.every(({ targets }) => targets.length === 5 && !targets.some((name) => name.includes('android'))));
  assert.equal(matchesTarget('cfg(target_os = "android")', 'aarch64-linux-android'), true);
  assert.equal(matchesTarget('cfg(target_os = "linux")', 'aarch64-linux-android'), false);
});

test('GPL-2.0-only is declined beside Apache-2.0 and requires its own text when taken', () => {
  const dir = crateDir({ 'LICENSE-APACHE': APACHE, 'LICENSE-GPLv2': `${GPL}\nGNU GENERAL PUBLIC LICENSE\n` });
  const pkg = { name: 'example', version: '1.0.0', manifest_path: join(dir, 'Cargo.toml') };
  const mitKey = mitNoticeKey(MIT_BODY);
  try {
    const [apache] = describePackages([{ ...pkg, license: 'Apache-2.0 OR GPL-2.0-only' }], mitKey);
    assert.deepEqual(apache.taken, ['Apache-2.0']);
    assert.deepEqual(apache.texts, []);
    const [gpl] = describePackages([{ ...pkg, license: 'GPL-2.0-only' }], mitKey);
    assert.deepEqual(
      gpl.texts.map((text) => text.path),
      ['LICENSE-GPLv2']
    );
    assert.throws(() => checkTexts([{ ...gpl, texts: [] }]), /no listed crate carries the text of GPL-2\.0-only/);
    assert.deepEqual(classify('GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007'), ['GPL']);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a crate without a licence, or a taken licence no listed crate carries a text of, stops the run', () => {
  const mitKey = mitNoticeKey(MIT_BODY);
  const dir = crateDir({ 'src/lib.rs': 'fn f() {}\n' });
  const pkg = (name, license) => ({
    name,
    version: '1.0.0',
    license,
    authors: [],
    manifest_path: join(dir, 'Cargo.toml'),
  });
  try {
    assert.throws(
      () => describePackages([pkg('nolicence', null)], mitKey),
      /^Error: nolicence 1\.0\.0: no licence expression/
    );
    assert.throws(
      () => describePackages([pkg('odd', 'MIT OR (Zlib')], mitKey),
      /^Error: odd 1\.0\.0: unclosed parenthesis/
    );
    assert.throws(
      () => describePackages([pkg('boost', 'BSL-1.0')], mitKey),
      /boost 1\.0\.0: no listed crate carries the text of BSL-1\.0/
    );
    assert.equal(describePackages([pkg('plain', 'MIT OR Apache-2.0')], mitKey).length, 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  const bsd3 = describeCrate(
    { name: 'b', version: '1.0.0', license: 'BSD-3-Clause' },
    [{ path: 'LICENSE', text: BSD, families: ['BSD-3-Clause'], kept: true }],
    mitKey
  );
  const bsd2 = describeCrate({ name: 'c', version: '1.0.0', license: 'BSD-2-Clause' }, [], mitKey);
  const llvm = describeCrate({ name: 'l', version: '1.0.0', license: 'Apache-2.0 WITH LLVM-exception' }, [], mitKey);
  assert.doesNotThrow(() => checkTexts([bsd3]));
  assert.throws(() => checkTexts([bsd3, bsd2]), /c 1\.0\.0: no listed crate carries the text of BSD-2-Clause/);
  assert.throws(
    () => checkTexts([llvm]),
    /l 1\.0\.0: no listed crate carries the text of Apache-2\.0 WITH LLVM-exception/
  );
});

test('only the notice of the phone may send the reader to the text of the Mozilla licence, and the file has to be that text', () => {
  const uniffi = { name: 'uniffi', version: '0.32.0', taken: ['MPL-2.0'], texts: [] };
  assert.throws(() => checkTexts([uniffi]), /uniffi 0\.32\.0: no listed crate carries the text of MPL-2\.0/);
  assert.doesNotThrow(() => checkTexts([uniffi], textsBeside(['MPL-2.0.txt'])));
  assert.deepEqual(textsBeside(), []);
  for (const text of ['', 'See https://mozilla.org/MPL/2.0/', 'This is free of any licence.'])
    assert.throws(
      () => textsBeside(['MPL-2.0.txt'], () => text),
      /LICENSES\/MPL-2\.0\.txt is not the text of one licence/,
      text
    );
  for (const set of ['core', 'desktop', 'engine']) assert.doesNotMatch(renderNotice([], set), /MPL-2\.0\.txt/);
  assert.match(renderNotice([], 'phone'), /MPL-2\.0\.txt/);
});

test('the notice lists each crate, falls back to authors, and shares texts beyond MIT.txt', () => {
  const mitKey = mitNoticeKey(`MIT-licensed components\n\n${MIT_BODY}\n`);
  const file = (path, text) => ({ path, text, families: classify(text), kept: true });
  const crates = [
    describeCrate(
      { name: 'a', version: '1.0.0', license: 'MIT', authors: [] },
      [file('LICENSE', `Copyright (c) 2020 A\n\n${MIT_BODY}`)],
      mitKey
    ),
    describeCrate(
      { name: 'b', version: '0.2.0', license: 'BSD-3-Clause', authors: ['B <b@x>'] },
      [file('LICENSE', BSD)],
      mitKey
    ),
    describeCrate(
      { name: 'c', version: '3.0.0', license: 'BSD-3-Clause', authors: ['C'] },
      [file('LICENSE', BSD.replace('2016 Dropbox, Inc.', '2020 C'))],
      mitKey
    ),
    describeCrate(
      { name: 'd', version: '1.0.0', license: 'Apache-2.0', authors: ['D'] },
      [file('LICENSE', APACHE)],
      mitKey
    ),
  ];
  const notice = renderNotice(crates);
  assert.match(notice, /^a 1\.0\.0 \[MIT\]\n {4}Copyright \(c\) 2020 A$/m);
  assert.match(
    notice,
    /^d 1\.0\.0 \[Apache-2\.0\]\n {4}\(no copyright line in its licence or attribution files or in the comments of its source files\) authors: D$/m
  );
  assert.match(
    notice,
    /^Text 1: LICENSE of b 0\.2\.0\nShared \(apart from copyright lines\) by: b 0\.2\.0, c 3\.0\.0$/m
  );
  assert.doesNotMatch(notice, /^Text 2:/m);
  assert.deepEqual([...listedCrates(notice)], ['a 1.0.0', 'b 0.2.0', 'c 3.0.0', 'd 1.0.0']);
});
