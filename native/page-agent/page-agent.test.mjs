import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { after, before, test } from 'node:test';
import { launch } from './chrome.mjs';

const script = await readFile(new URL('./page-agent.js', import.meta.url), 'utf8');
let chrome;
let main;
let other;
const servers = [];
const pages = new Map();
async function serve() {
  const server = createServer((request, response) => {
    response.setHeader('Content-Type', 'text/html; charset=utf-8');
    response.end(`<!doctype html><meta charset=utf-8>${pages.get(request.url) || ''}`);
  });
  servers.push(server);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return `http://127.0.0.1:${server.address().port}`;
}

before(async () => {
  main = await serve();
  other = await serve();
  chrome = await launch();
  await chrome.call('Page.addScriptToEvaluateOnNewDocument', {
    source: `if (window === window.top) {
    window.ask = (${script})(location.search ? {evaluate:true, web:location.search === '?web', events:true, noEditor:location.search === '?plain'} : undefined);
  }`,
  });
});
after(async () => {
  try {
    await chrome?.close();
  } finally {
    await Promise.all(servers.map((server) => new Promise((resolve) => server.close(resolve))));
  }
});
async function load(html, allow = false) {
  const path = `/${pages.size}${typeof allow === 'string' ? `?${allow}` : allow ? '?evaluate' : ''}`;
  pages.set(path, html);
  await chrome.navigate(main + path);
}
const js = (expression) => chrome.evaluate(expression);
const expression = (request) => `ask(${JSON.stringify(JSON.stringify(request))})`;
async function answer(request) {
  const raw = await js(expression(request));
  assert.equal(typeof raw, 'string');
  return JSON.parse(raw);
}
async function ok(request) {
  const result = await answer(request);
  assert.ok(Object.hasOwn(result, 'ok'), JSON.stringify(result).slice(0, 500));
  return result.ok;
}
const snapshot = (fields = {}) => ok({ do: 'snapshot', mode: 'full', ...fields });
const call = (snapshotId, ref, name, ...args) => ok({ do: 'call', snapshotId, ref, name, args });
const run = (name, ...args) => ok({ do: 'run', name, args });
const read = (options = {}, kind = 'text') => ok({ do: 'read', kind, options });
const named = (s, label) => {
  const item = s.payload.elements.find((entry) => entry.name === label);
  assert.ok(item, `Missing ${label}: ${JSON.stringify(s.payload.elements).slice(0, 600)}`);
  return item;
};

test('snapshot infers names, roles and states and does not edit the page', async () => {
  await load(`<title>Inbox</title><h1>Messages</h1>
    <label for=q>Search</label><input id=q type=search required value=notice>
    <input type=text placeholder=Recipient readonly><textarea title=Message></textarea>
    <button disabled aria-label=Send>Ignored</button><a href=/home><img alt=Home></a>
    <span hidden id=t>Pin</span><span id=u>message</span><button aria-labelledby="t u" aria-pressed=true>Star</button>
    <label><input type=checkbox checked>Notify</label><input type=radio aria-label=Never>
    <input type=range aria-label=Volume><input type=number aria-label=Count><input type=image alt=Save>
    <select aria-label=Folder><option>New</option></select><select multiple aria-label=Tags></select>
    <div role=switch aria-checked=true>Dark</div><input type=file multiple accept="image/*" aria-label=Upload>
    <div hidden><button>Invisible</button></div><button style="visibility:hidden">Missing</button>
    <div style="opacity:0"><a href="#">Silent</a></div><div aria-hidden=true><button>Hidden</button></div>
    <script>q.focus(); window.events=0;
    for(const name of ['input','change','click','focus','scroll','blur','keydown']) document.addEventListener(name,()=>events++,true);
    new MutationObserver(()=>events++).observe(document,{subtree:true,childList:true,attributes:true});</script>`);
  await js('events=0');
  const html = await js('document.documentElement.outerHTML');
  const s = await snapshot();
  assert.equal(await js('document.documentElement.outerHTML'), html);
  assert.equal(await js('events'), 0);
  assert.equal(s.payload.snapshotId, s.snapshotId);
  assert.deepEqual(s.payload.headings, ['heading Messages']);
  for (const [name, role] of Object.entries({
    Search: 'searchbox',
    Recipient: 'textbox',
    Message: 'textbox',
    Send: 'button',
    Home: 'link',
    'Pin message': 'button',
    Notify: 'checkbox',
    Never: 'radio',
    Volume: 'slider',
    Count: 'spinbutton',
    Save: 'button',
    Folder: 'combobox',
    Tags: 'listbox',
    Dark: 'switch',
  })) {
    assert.equal(named(s, name).role, role);
  }
  assert.equal(named(s, 'Search').value, 'notice');
  assert.ok(named(s, 'Home').href.endsWith('/home'));
  for (const [label, state] of [
    ['Search', 'required'],
    ['Search', 'focused'],
    ['Recipient', 'readonly'],
    ['Send', 'disabled'],
    ['Pin message', 'pressed=true'],
    ['Notify', 'checked'],
    ['Never', 'unchecked'],
    ['Dark', 'checked'],
    ['Upload', 'file-input'],
    ['Upload', 'multiple'],
    ['Upload', 'accept=image/*'],
  ]) {
    assert.ok(named(s, label).states.includes(state), `${label}: ${state}`);
  }
  assert.equal(s.payload.elements.length, 15);
  assert.equal((await call(s.snapshotId, named(s, 'Notify').ref, 'read-checked')).checked, true);
  assert.equal((await call(s.snapshotId, named(s, 'Upload').ref, 'element-probe')).fileInput, true);
  assert.equal(await call(s.snapshotId, named(s, 'Recipient').ref, 'editability'), 'element is readonly');
  assert.deepEqual(await ok({ do: 'revision' }), { revision: s.revision, observation: s.observation });
});

test('cap and rank after matching the full list, not the first screen', async () => {
  await load(Array.from({ length: 5000 }, (_, i) => `<a style="display:block" href="/item/${i}">Link ${i}</a>`).join(''));
  const s = await snapshot({ maxElements: 7, textChars: 30 });
  assert.equal(s.payload.totalElements, 5000);
  assert.equal(s.payload.elements.length, 7);
  assert.equal(s.payload.text.length, 30);
  assert.equal(s.payload.textClipped, true);
  const result = await snapshot({ mode: 'query', query: '4999', maxElements: 1 });
  assert.equal(result.payload.unfilteredElements, 5000);
  assert.equal(named(result, 'Link 4999').matchField, 'name');
  assert.equal(named(result, 'Link 4999').inViewport, false);
  assert.equal((await snapshot({ mode: 'query', query: '/^link 4998$/i' })).payload.totalElements, 1);
  assert.ok((await snapshot({ mode: 'viewport' })).payload.elements.every((entry) => entry.inViewport));
});

test('open shadows, same-origin frames, opaque frame counts and bordered rectangles', async () => {
  pages.set('/same', '<body style="margin:0"><button style="position:absolute;left:7px;top:9px">Inner</button>');
  pages.set('/other', '<button>Do not return</button>');
  await load(`<div id=host></div><script>
    host.attachShadow({mode:'open'}).innerHTML='<span id=title>Shadow</span><button aria-labelledby=title>X</button>'</script>
    <iframe src=/same style="position:absolute;left:50px;top:90px;border:4px solid;padding:3px"></iframe><iframe src="${other}/other"></iframe>`);
  const s = await snapshot();
  assert.equal(s.payload.crossOriginFrames, 1);
  assert.equal(s.payload.elements.length, 2);
  assert.ok(named(s, 'Shadow').ref);
  assert.doesNotMatch(JSON.stringify(s), /Do not return/);
  const inner = named(s, 'Inner');
  const rect = await call(s.snapshotId, inner.ref, 'ref-rect');
  assert.equal(rect.x, 64);
  assert.equal(rect.y, 106);
  const point = await call(s.snapshotId, inner.ref, 'ref-point-probe');
  assert.equal(point.x, rect.x + rect.width / 2);
  assert.equal(point.y, rect.y + rect.height / 2);
  const frames = (await read({}, 'frames')).payload.frames;
  assert.equal(frames.length, 2);
  assert.equal(frames[1].parentFrameId, frames[0].frameId);
  assert.equal((await read({}, 'documents')).payload.documents[1].frameId, frames[1].frameId);
  assert.equal((await read({ frame: { frameId: frames[1].frameId } })).payload.text, 'Inner');
  assert.match((await read()).payload.text, /Shadow/);
  assert.equal((await run('approval-inspect', '__scan_sensitive__')).unreadableFrames, 1);
  await js(`host.shadowRoot.querySelector('button').textContent='Changed'`);
  const first = await ok({ do: 'revision' });
  assert.ok(first.revision > s.revision);
  await js(`document.querySelector('iframe').contentDocument.body.id='changed'`);
  assert.ok((await ok({ do: 'revision' })).revision > first.revision);
  await js(`document.querySelector('iframe').remove()`);
  assert.equal((await answer({ do: 'call', snapshotId: s.snapshotId, ref: inner.ref, name: 'ref-rect' })).no, 'gone');
});

test('mint, stale generations, detached nodes and no ref reuse', async () => {
  await load('<button id=a>First</button><button id=b>Second</button><p>Body</p>');
  const s = await snapshot();
  const ref = named(s, 'First').ref;
  assert.match(ref, /^e\d+$/);
  const mint = (selector, limit = 50) => ok({ do: 'mint', snapshotId: s.snapshotId, selector, limit });
  assert.ok((await mint('[')).invalid);
  assert.deepEqual(await mint('button', 1), { count: 2, matches: [] });
  assert.equal((await mint('#a')).matches[0].ref, ref);
  const minted = (await mint('p')).matches[0].ref;
  assert.equal(await call(s.snapshotId, minted, 'connected'), true);
  assert.equal((await run('selector-query', s.snapshotId, 'p', 50)).matches[0].ref, minted);
  const fresh = await snapshot();
  assert.equal(named(fresh, 'First').ref, ref);
  const request = { do: 'call', snapshotId: s.snapshotId, ref, name: 'ref-rect' };
  assert.equal((await answer(request)).no, 'staleSnapshot');
  await js('a.replaceWith(a.cloneNode(true))');
  assert.equal((await answer({ ...request, snapshotId: fresh.snapshotId })).no, 'gone');
  const next = await snapshot();
  assert.ok(![ref, minted, named(s, 'Second').ref].includes(named(next, 'First').ref));
  assert.equal(named(s, 'Second').ref, named(next, 'Second').ref);
});

test('secret values are absent from whole answers, including names, text, attributes, probes and errors', async () => {
  const hints = [
    'type=password',
    'autocomplete="section-a one-time-code"',
    'autocomplete=cc-number',
    'autocomplete=cc-csc',
    'autocomplete=current-password',
    'autocomplete=new-password',
    'autocomplete=cc-exp',
    'autocomplete=cc-exp-year',
    'autocomplete=cc-exp-month',
    'name=cvv',
    'data-sensitive=true',
    'aria-secret=true',
    'style="-webkit-text-security:disc"',
    'name=api_key',
    'name=pin',
    'name=cardNumber',
    'type=text',
  ];
  const controls = hints.map((hint, i) => `<input ${hint} aria-label="Field ${i}" value="${i === 16 ? '4111111111111111' : `NEVER${i}END`}">`);
  await load(
    `<form>${controls.join('')}<input type=password aria-label=Empty><input id=changed type=password value=NEVERalpha aria-label=Changed>
    <input type=hidden name=password value=NEVERhidden><textarea autocomplete=one-time-code aria-label=Code>NEVERarea</textarea>
    <div contenteditable=true data-sensitive=true aria-label=Editor>NEVEReditor</div><button>Submit</button></form>
    <script>changed.type='text';</script>`,
    true
  );
  const assertClean = (value) => assert.doesNotMatch(JSON.stringify(value), /NEVER|4111111111111111/);
  const s = await snapshot();
  assertClean(s);
  assert.equal(s.payload.elements.length, hints.length + 5);
  for (const entry of s.payload.elements) {
    if (entry.name === 'Submit') continue;
    assert.equal(entry.sensitive, true, entry.name);
    assert.equal(entry.filled, entry.name !== 'Empty', entry.name);
    assert.equal(Object.hasOwn(entry, 'value'), false);
  }
  for (const kind of ['frames', 'documents', 'text']) assertClean(await read({ includeHidden: true }, kind));
  assertClean(await read({ selector: '*', attributes: ['VaLuE', 'title', 'aria-label', 'name', 'style'] }));
  assertClean(await ok({ do: 'mint', snapshotId: s.snapshotId, selector: 'input,textarea,div', limit: 50 }));
  assertClean(await ok({ do: 'revision' }));
  assertClean(await ok({ do: 'quiet' }));
  assertClean(await run('visual-locator', ''));
  assertClean(await run('scroll-text', 'never'));
  assertClean(await run('approval-inspect', [{ selector: 'button' }, { selector: '#changed' }]));
  assert.equal((await run('approval-inspect', '__scan_sensitive__')).hasPopulatedSensitive, true);
  assertClean(await run('payment-evidence', { selector: 'button' }));
  const ref = named(s, 'Changed').ref;
  for (const name of [
    'focus-ref',
    'read-editor-text',
    'read-checked',
    'read-select-options',
    'payment-evidence',
    'approval-inspect',
    'ref-rect',
    'ref-point-probe',
  ]) {
    assertClean(await call(s.snapshotId, ref, name));
  }
  assertClean(await call(s.snapshotId, ref, 'fill-ref', 'NEVERreplacement'));
  assertClean(await call(s.snapshotId, ref, 'select-native', ['NEVERreplacement']));
  assertClean(await answer({ do: 'evaluate', text: 'changed.value' }));
  assert.equal((await answer({ do: 'evaluate', ref, text: 'element.value' })).no, 'refused');
  assertClean(await snapshot());
});

test('fill, focus, native and custom selections dispatch only the requested edits', async () => {
  await load(`<input id=person placeholder=Name><textarea aria-label=Notes></textarea>
    <select aria-label=Seat><option value=a>Aisle</option><option value=w>Window</option><option disabled>Full</option></select>
    <button aria-haspopup=listbox aria-controls=choices onclick="choices.hidden=false">Choose</button>
    <div id=choices role=listbox hidden><div role=option data-value=cat onclick="window.picked='Cat'">Cat</div></div>
    <script>window.log=[]; for(const event of ['input','change']) document.addEventListener(event,e=>log.push(e.type));</script>`);
  const s = await snapshot();
  const act = (name, op, ...args) => call(s.snapshotId, named(s, name).ref, op, ...args);
  assert.equal((await act('Name', 'fill-ref', 'Ada')).value, 'Ada');
  assert.equal(await js('person.value'), 'Ada');
  assert.equal((await act('Notes', 'focus-ref')).sensitive, false);
  assert.equal(await js('document.activeElement.localName'), 'textarea');
  assert.deepEqual((await act('Seat', 'read-select-options')).options, ['Aisle [selected]', 'Window', 'Full [disabled]']);
  assert.match((await act('Seat', 'select-native', ['Full'])).error, /disabled/);
  assert.deepEqual(await act('Seat', 'select-native', ['Window']), { values: ['w'] });
  assert.deepEqual(await js('window.log'), ['input', 'change', 'input', 'change']);
  assert.equal((await act('Choose', 'pick-custom', 'cat')).pending, true);
  assert.deepEqual(await act('Choose', 'open-custom'), {});
  assert.deepEqual(await act('Choose', 'pick-custom', 'cat'), { values: ['Cat'] });
  assert.equal(await js('window.picked'), 'Cat');
});

test('an engine without an editor for rich text says so and touches nothing', async () => {
  const html = `<input aria-label=Plain><textarea aria-label=Area></textarea><div contenteditable role=textbox aria-label=Rich>there</div>
    <script>document.addEventListener('focusin', (event) => { document.title += event.target.localName; });</script>`;
  for (const engine of ['plain', 'evaluate']) {
    await load(html, engine);
    const s = await snapshot();
    for (const name of ['fill-ref', 'focus-ref']) {
      const answer = await call(s.snapshotId, named(s, 'Rich').ref, name, 'new');
      if (engine === 'plain') assert.match(answer.error, /no editor for rich text/);
      else assert.equal(answer.error, undefined);
    }
    assert.equal(await js('document.title'), engine === 'plain' ? '' : 'div');
    for (const name of ['Plain', 'Area'])
      assert.equal((await call(s.snapshotId, named(s, name).ref, 'fill-ref', 'new')).value, 'new');
  }
});

test('an element far down in a frame far down is brought into view', async () => {
  await load(`<div style="height:2000px"></div><iframe style="width:300px;height:200px"
    srcdoc="<div style='height:900px'></div><button>Deep</button><div style='height:900px'></div>"></iframe><div style="height:2000px"></div>`);
  await js(`new Promise((resolve) => { const wait = () => document.querySelector('iframe').contentDocument?.querySelector('button')
    ? resolve() : setTimeout(wait, 10); wait(); })`);
  const s = await snapshot();
  const { x, y } = await call(s.snapshotId, named(s, 'Deep').ref, 'ref-point-probe');
  assert.equal(await js(`document.elementFromPoint(${x}, ${y}).localName`), 'iframe');
  assert.equal(
    await js(`(() => { const frame = document.querySelector('iframe'); const at = frame.getBoundingClientRect();
    return frame.contentDocument.elementFromPoint(${x} - at.left - frame.clientLeft, ${y} - at.top - frame.clientTop).localName; })()`),
    'button'
  );
});

test('coverage, scrolling, current viewport coordinates and quiet counters', async () => {
  await load(`<button id=target>Under</button><div id=cover style="position:absolute;inset:0;background:red"></div>
    <div style="height:1500px"></div><button id=last>Travel here</button><div style="height:800px"></div>`);
  const s = await snapshot();
  const covered = await call(s.snapshotId, named(s, 'Under').ref, 'ref-point-probe');
  assert.equal(covered.error, 'covered');
  assert.equal(covered.coveringSelector, '#cover');
  const ref = named(s, 'Travel here').ref;
  const inside = ({ x, y }) => js(`${x} > 0 && ${y} > 0 && ${x} < innerWidth && ${y} < innerHeight`);
  // A button below the fold is brought up, for the press and for its picture.
  const point = await call(s.snapshotId, ref, 'ref-point-probe');
  assert.equal(await inside(point), true);
  assert.equal(await js(`document.elementFromPoint(${point.x}, ${point.y}).id`), 'last');
  const there = await js('scrollY');
  assert.ok(there > 0);
  // It can be pressed where it is now, so the page stays.
  await run('scroll-page', 0, 100);
  assert.equal((await call(s.snapshotId, ref, 'ref-point-probe')).y, point.y - 100);
  assert.equal(await js('scrollY'), there + 100);
  await js('scrollTo(0, 0)');
  assert.equal(await inside(await call(s.snapshotId, ref, 'ref-rect')), true);
  assert.ok((await js('scrollY')) > 0);
  assert.ok((await ok({ do: 'revision' })).revision > s.revision);
  assert.equal((await call(s.snapshotId, ref, 'scroll-within-ref', 0, 100)).changed, true);
  const match = await run('scroll-text-match', 'travel');
  assert.equal(match.text, 'Travel here');
  assert.equal((await run('scroll-text-apply', match.token)).scrolled, true);
  assert.equal((await run('scroll-text-apply', match.token)).scrolled, false);
  assert.ok((await call(s.snapshotId, ref, 'ref-point-probe')).y > 0);
  assert.equal((await run('page-geometry')).height, await js('innerHeight'));
  const quiet = await ok({ do: 'quiet' });
  assert.equal(quiet.loading, false);
  assert.equal(quiet.pendingFonts + quiet.pendingImages, 0);
  await js('target.textContent="New"');
  assert.ok((await ok({ do: 'quiet' })).mutations > quiet.mutations);
});

test('reads page in UTF-16 parts, with hidden text opt-in and table rows', async () => {
  await load('<p>Hello🙂there</p><div hidden>Behind</div><table><tr><th>X</th><th>Y</th></tr><tr id=row><td>1</td><td>2</td></tr></table>');
  const first = await read({ maxChars: 6 });
  assert.equal(first.payload.text, 'Hello');
  assert.ok(first.truncated);
  const rest = await read({ offset: 5 });
  assert.match(rest.payload.text, /^🙂there/);
  assert.doesNotMatch(rest.payload.text, /Behind/);
  assert.match((await read({ includeHidden: true })).payload.text, /Behind/);
  const table = await read({ selector: '#row', attributes: ['id'] });
  assert.equal(table.payload.columns, 'X | Y');
  assert.deepEqual(table.payload.rows, [{ name: '', text: '1 | 2', attributes: { id: 'row' } }]);
});

test('approval recognises a plain search on the button and on Enter', async () => {
  const names = [
    'q',
    'query',
    'search',
    'keyword',
    '검색',
    '検索',
    '搜索',
    '搜尋',
    'Suche',
    'buscar',
    'rechercher',
    'cerca',
    'pesquisar',
    'поиск',
    'tìm kiếm',
  ];
  const cases = [
    ...names.map((name) => [`<form method=GET><input type=hidden name=sort><input aria-label="${name}"><button>Go</button></form>`, true]),
    ['<form><input name=q><button>Go</button></form>', true],
    ['<form role=search><input><button>Go</button></form>', true],
    ['<search><input><button>Go</button></search>', true],
    ['<div role=search><input><button>Go</button></div>', true],
    ['<form><input type=search><button>Go</button></form>', true],
    ['<form><input role=searchbox><button>Go</button></form>', true],
    ['<form method=post><input name=q><button>Go</button></form>', false],
    ['<form><input type=search><button formmethod=post>Go</button></form>', false],
    ['<form role=search><input><input type=password><button>Go</button></form>', false],
    ['<form><input name=q><input type=file><button>Go</button></form>', false],
    ['<form><input name=q><textarea></textarea><button>Go</button></form>', false],
    ['<form><input name=q><input name=message><button>Go</button></form>', false],
    ['<form><input name=request><button>Search</button></form>', false],
    ['<div><input type=search><button>Go</button></div>', false],
  ];
  await load(cases.map(([html], i) => `<section id=c${i}>${html}</section>`).join(''));
  for (const [i, [html, expected]] of cases.entries()) {
    await js(`document.querySelector('#c${i} input:not([type=hidden])').focus()`);
    const results = await run('approval-inspect', [{ selector: `#c${i} button` }, { useActive: true }]);
    assert.deepEqual(
      results.map((r) => r.isSearchForm === true),
      [expected, expected],
      html
    );
  }
});

test('approval and payment agree on a submitter and keep identities private', async () => {
  await load(
    `<form action=/pay><label>Buyer<input value=Ada></label><input autocomplete=cc-number><button style="background:red">Pay now</button></form>`
  );
  const s = await snapshot();
  const ref = named(s, 'Pay now').ref;
  const details = await call(s.snapshotId, ref, 'approval-inspect');
  assert.equal(details.isSubmitControl, true);
  assert.equal(details.receiverUrl, `${main}/pay`);
  assert.equal(details.formFields[0].value, 'Ada');
  assert.equal((await run('approval-inspect', [{ selector: 'button' }]))[0].elementKey, details.elementKey);
  assert.equal(await call(s.snapshotId, ref, 'node-identity'), details.elementKey);
  assert.deepEqual(await call(s.snapshotId, ref, 'connected-key'), { connected: true, key: details.elementKey });
  assert.equal((await call(s.snapshotId, ref, 'payment-evidence')).payment, true);
  assert.equal((await run('payment-evidence', { selector: 'button' })).pageCardEvidence, true);
  assert.equal((await run('visual-locator', 'red button', 1)).candidates[0].name, 'Pay now');
  assert.equal(await js(`Symbol.for('mixdog.approval.nodes') in window`), false);
});

test('patched page prototypes and globals do not participate in dispatch or serialization', async () => {
  await load(`<button>Safe</button><input placeholder=Name><script>
    const broken=()=>{throw Error('patched')};
    JSON.stringify=JSON.parse=Array.prototype.map=Array.prototype.push=Array.prototype.sort=window.Map=broken;
    document.querySelectorAll=Object.prototype.toJSON=broken;
  </script>`);
  const s = await snapshot();
  assert.equal(named(s, 'Safe').role, 'button');
  assert.equal((await call(s.snapshotId, named(s, 'Name').ref, 'fill-ref', 'Hello')).value, 'Hello');
  assert.equal((await read({ selector: 'button' })).payload.rows[0].text, 'Safe');
  assert.equal((await run('visual-locator', 'safe')).candidates[0].name, 'Safe');
  assert.equal((await ok({ do: 'mint', snapshotId: s.snapshotId, selector: 'button', limit: 1 })).count, 1);
  assert.equal(JSON.parse(await js(`ask('{')`)).no, 'badRequest');
});

test('evaluation is opt-in, ref-aware, bounded and cycle safe', async () => {
  await load('<p>Default</p>');
  assert.equal((await answer({ do: 'evaluate', text: '1+2' })).no, 'refused');
  assert.equal((await answer({ do: 'run', name: 'constructor', args: ['return 42'] })).no, 'badRequest');
  await load('<button>Run</button>', true);
  const s = await snapshot();
  const evaluate = (text, ref) => ok({ do: 'evaluate', text, ref });
  assert.equal(await evaluate('1+2'), 3);
  assert.equal(await evaluate('this===element && element.textContent', named(s, 'Run').ref), 'Run');
  const value = await evaluate('(()=>{const x={f:function greet(){}, get unread(){ throw Error() }};x.me=x;return x})()');
  assert.match(value.f, /greet/);
  assert.match(value.me, /circular/i);
  assert.equal(value.unread, '[Accessor]');
  const large = await evaluate(`'가'.repeat(1100000)`);
  assert.ok(Buffer.byteLength(large) <= 1000000 && large.endsWith('…'));
  const error = await answer({ do: 'evaluate', text: `throw new Error('test error')` });
  assert.equal(error.no, 'threw');
  assert.match(error.why, /test error/);
  assert.ok(error.line > 0 && error.column > 0);
  assert.equal((await answer({ do: 'evaluate', text: `throw {toString(){throw 1}}` })).no, 'threw');
});

test('a script that opened a sign-in ran, a second one is refused before it runs', async () => {
  await load('<main></main>', 'web');
  const attempt = { do: 'evaluate', text: `document.querySelector('main').innerHTML += '<input type=password>'; 42` };
  const first = await answer(attempt);
  assert.equal(first.no, 'refused');
  assert.match(first.why, /script ran.*result.*kept back.*credential field/i);
  assert.deepEqual(await answer(attempt), { no: 'refused', why: 'A credential field is present' });
  assert.equal(await js('document.querySelectorAll("input").length'), 1);
});

test('a script that comes to a promise is asked for its value', async () => {
  await load('<p id=text>Before</p>', true);
  const begins = async (text) => (await answer({ do: 'evaluate', text })).pending;
  const ends = async (id) => {
    for (;;) {
      const said = await answer({ do: 'settled', id });
      if (said.pending !== id) return said;
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
  };
  const id = await begins(`(async () => { await new Promise(r => setTimeout(r, 40)); text.textContent = 'After'; return {n: 7} })()`);
  assert.ok(id > 0);
  assert.deepEqual(await answer({ do: 'settled', id }), { pending: id });
  assert.deepEqual((await ends(id)).ok, { n: 7 });
  assert.equal(await js('text.textContent'), 'After');
  assert.equal((await answer({ do: 'settled', id })).no, 'gone', 'it is told once');
  const broken = await ends(await begins(`Promise.reject(new Error('no luck'))`));
  assert.equal(broken.no, 'threw');
  assert.match(broken.why, /no luck/);
  // What a page has made to look like a promise is a value like any other.
  assert.equal(typeof (await ok({ do: 'evaluate', text: '({then(f) { f(1) }})' })).then, 'string');
  // A secret that a script waits for is not told either.
  const secret = await begins(`(async () => { document.body.innerHTML = '<input type=password value=NOT_VISIBLE>'; return 1 })()`);
  assert.equal(secret === undefined || (await ends(secret)).no === 'refused', true);
  await load('<p>Default</p>');
  assert.equal((await answer({ do: 'settled', id: 1 })).no, 'refused');
});

test('same-turn mutations are drained before disclosure and remain sensitive after a reveal', async () => {
  await load('<input id=box aria-label=Entry><div id=host></div>', true);
  const raw = await js(`(()=>{
    box.type='password'; box.value='NOT_VISIBLE'; box.type='text';
    return ${expression({ do: 'snapshot', mode: 'full' })};
  })()`);
  assert.doesNotMatch(raw, /NOT_VISIBLE/);
  const entry = named(JSON.parse(raw).ok, 'Entry');
  assert.equal(entry.sensitive, true);
  assert.equal(entry.filled, true);
  await js(`host.attachShadow({mode:'open'}).innerHTML='<input type=password aria-label=Inside value=PRIVATE_VALUE>'`);
  const first = await snapshot();
  assert.equal(named(first, 'Inside').sensitive, true);
  await js(`host.shadowRoot.querySelector('input').type='text'`);
  assert.doesNotMatch(JSON.stringify(await snapshot()), /NOT_VISIBLE|PRIVATE_VALUE/);
  assert.equal((await answer({ do: 'evaluate', text: 'throw Error(box.value)' })).no, 'refused');
});

test('a viewport change invalidates geometry without retiring refs', async () => {
  await load('<button>Still here</button>');
  const first = await snapshot();
  try {
    await chrome.call('Emulation.setDeviceMetricsOverride', { width: 411, height: 522, deviceScaleFactor: 1, mobile: false });
    const next = await ok({ do: 'revision' });
    assert.ok(next.revision > first.revision);
    assert.equal(next.observation.split(':')[2], '411');
    assert.equal(await call(first.snapshotId, named(first, 'Still here').ref, 'connected'), true);
  } finally {
    await chrome.call('Emulation.clearDeviceMetricsOverride');
  }
});

test('snapshot of 20,000 elements', async (t) => {
  await load(
    `<main>${Array.from({ length: 20000 }, (_, i) => (i % 100 === 0 ? `<button>Item ${i}</button>` : '<span>cell </span>')).join('')}</main>`
  );
  const [elapsed, raw] = await js(
    `(()=>{const start=performance.now();const raw=${expression({ do: 'snapshot', mode: 'full' })};return [performance.now()-start,raw]})()`
  );
  t.diagnostic(`20,000 elements: ${elapsed.toFixed(1)} ms`);
  const result = JSON.parse(raw).ok.payload;
  assert.ok(result.scanned >= 20000 && !result.scanCapped);
  assert.equal(result.totalElements, 200);
  assert.ok(elapsed < 400);
});

test('the agent runs in strict mode but the model script need not', async () => {
  await load('<button>Test</button>', true);
  await js(`Object.defineProperty(document.body, 'shadowRoot', {
    get: function getter() { window.strictCaller = getter.caller === null; return null; }
  })`);
  await snapshot();
  assert.equal(await js('strictCaller'), true);
  assert.equal(await ok({ do: 'evaluate', text: 'undeclaredName = 7' }), 7);
});

test('empty credentials stop web evaluation, not development on this computer', async () => {
  for (const field of ['type=password', 'autocomplete=one-time-code', 'autocomplete=cc-number', 'name=cardNumber']) {
    await load(`<input ${field}>`, 'web');
    assert.equal((await answer({ do: 'evaluate', text: '42' })).no, 'refused', field);
    await load(`<input ${field}>`, true);
    assert.equal(await ok({ do: 'evaluate', text: '42' }), 42);
  }
});

async function typeText(selector, text) {
  await js(`document.querySelector(${JSON.stringify(selector)}).focus()`);
  for (const letter of text) await chrome.call('Input.insertText', { text: letter });
}

test('typing, deleting and starting over keep whole secrets, not every prefix', async () => {
  await load('<form><input id=a type=password><input id=b type=password></form><p>Forgot your password? password2026</p>', 'web');
  await typeText('#a', 'password2026');
  assert.equal((await read()).payload.text, 'Forgot your password? [REDACTED]');
  // What the field holds at this moment is hidden, even if it is a word of the page.
  await js(`a.value='password'; a.dispatchEvent(new Event('input'))`);
  assert.equal((await read()).payload.text, 'Forgot your [REDACTED]? [REDACTED]');
  await js(`a.value=''`);
  await typeText('#a', 'second-entry');
  await typeText('#b', 'a-new-and-longer-secret');
  await js(`document.querySelector('form').remove(); document.querySelector('p').append(' second-entry a-new-and-longer-secret')`);
  assert.equal((await read()).payload.text, 'Forgot your password? [REDACTED] [REDACTED] [REDACTED]');
});

test('a secret stays hidden after its field is gone, also where a longer one begins with it', async () => {
  for (const order of [
    ['#a', '#b'],
    ['#b', '#a'],
  ]) {
    await load('<form><input id=a type=password><input id=b type=password></form><p>1234 or 12345678</p>', 'web');
    for (const field of order) await typeText(field, field === '#a' ? '1234' : '12345678');
    await js(`document.querySelector('form').remove()`);
    assert.equal((await read()).payload.text, '[REDACTED] or [REDACTED]');
  }
});

test('a secret with which another one begins is hidden as well', async () => {
  await load('<input type=password value=1234><input type=password value=12345678><p>1234 or 12345678</p>');
  assert.equal((await read()).payload.text, '[REDACTED] or [REDACTED]');
});

test('a longer secret wins before text, names or rows are read', async () => {
  await load('<input type=password value=word><input type=password value=password2026><button>password2026</button>');
  assert.equal(named(await snapshot(), '[REDACTED]').role, 'button');
  assert.equal((await read({ selector: 'button' })).payload.rows[0].text, '[REDACTED]');
});

test('a populated web credential closes evaluation and promise replies until a new document', async () => {
  for (const field of ['type=password', 'autocomplete=one-time-code']) {
    await load('<main></main>', 'web');
    const { pending } = await answer({ do: 'evaluate', text: 'Promise.resolve(42)' });
    assert.ok(pending);
    await js(`document.querySelector('main').innerHTML='<input ${field}>'`);
    await typeText('input', 'x');
    await js(`document.querySelector('input').remove()`);
    const replies = [await answer({ do: 'evaluate', text: '42' }), await answer({ do: 'settled', id: pending })];
    assert.deepEqual(
      replies.map((r) => r.no),
      ['refused', 'refused']
    );
  }
  await load('<input type=password value=filled>', 'web');
  await snapshot();
  await js(`document.querySelector('input').remove()`);
  assert.equal((await answer({ do: 'evaluate', text: '42' })).no, 'refused');
  await load('<p>Next</p>', 'web');
  assert.equal(await ok({ do: 'evaluate', text: '42' }), 42);
});

test('input and change protect the last sixteen values after removal', async () => {
  await load('<input type=password>', true);
  await js(`const field = document.querySelector('input');
    for (let i = 10; i <= 26; i++) {
      field.value = 'test' + i;
      field.dispatchEvent(new Event(i % 2 ? 'input' : 'change'));
    }
    console.log('test25'); field.remove(); document.body.textContent = 'test10 test11 test26';`);
  const result = await answer({ do: 'read', kind: 'text' });
  assert.match(result.ok.payload.text, /test10/);
  assert.doesNotMatch(JSON.stringify(result), /test11|test25|test26/);
  assert.equal(await ok({ do: 'evaluate', text: '"test26"' }), '[REDACTED]');
});

test('wrapped single boxes remember each visible group even when the page takes it away on input', async () => {
  const boxes = (digits) => Array.from(digits, (digit) => `<span><input maxlength=1 value="${digit}"></span>`).join('<b>-</b>');
  await load(
    `<form><div>${boxes('5382')}</div><div>${boxes('7496')}</div></form>
    <form>${boxes('983')}<input maxlength=1 hidden></form><p>5382 / 7496 / 983</p>`,
    'web'
  );
  assert.equal((await ok({ do: 'masks' })).rects.length, 8);
  assert.equal((await snapshot()).payload.elements.filter((item) => item.sensitive).length, 8);
  await js('document.forms[0].remove()');
  assert.equal((await read()).payload.text.split('\n').at(-1), '[REDACTED] / [REDACTED] / 983');
  await load(`<form><div>${boxes('9142')}</div>-<div>${boxes('23')}</div></form><p>914223</p>`, 'web');
  assert.equal((await ok({ do: 'masks' })).rects.length, 6);
  assert.equal((await read()).payload.text.split('\n').at(-1), '[REDACTED]');
  await load(`<form>${boxes('91422')}<input maxlength=1 id=last oninput="this.form.remove()"></form><p>914223</p>`, 'web');
  await typeText('#last', '3');
  assert.equal((await read()).payload.text, '[REDACTED]');
  assert.equal((await answer({ do: 'evaluate', text: '42' })).no, 'refused');
});

test('card security codes are redacted as whole words only, including three digits', async () => {
  for (const [hint, digits] of [
    ['autocomplete=cc-csc', '737'],
    ['type=password autocomplete=cc-csc', '718'],
    ['type=password name=cvc', '829'],
    ['name=cvv', '6842'],
    ['name=cardSecurityCode', '395'],
  ]) {
    await load(`<input ${hint}><p>${digits}, X${digits} ${digits}0</p>`, 'web');
    await typeText('input', digits);
    const expected = `[REDACTED], X${digits} ${digits}0`;
    assert.equal((await read()).payload.text, expected);
    await js(`document.querySelector('input').remove()`);
    assert.equal((await read()).payload.text, expected);
  }
});

test('numeric labels distinguish ordinary codes from credentials across languages', async () => {
  const ordinary = [
    'shopping',
    'Shipping',
    'spotPrice',
    'rootPath',
    'businessName',
    'ZIP code',
    'postal code',
    'Post code',
    'country code',
    'area code',
    'discount code',
    'coupon code',
    'promo code',
    'voucher code',
    'product code',
    'item code',
    '우편번호',
    '국가 번호',
    '쿠폰 코드',
    '할인 코드',
    '상품 코드',
    '郵便番号',
    'クーポンコード',
    '邮政编码',
    '优惠码',
  ];
  const secret = [
    'OTP',
    'PIN',
    'SSN',
    'your_pin',
    'Verification code',
    'Security code',
    'Code',
    '비밀번호',
    '인증 번호',
    '인증코드',
    '보안 코드',
    'パスワード',
    '認証コード',
    '確認コード',
    '暗証番号',
    '密码',
    '密碼',
    '验证码',
    '驗證碼',
  ];
  for (const [names, sensitive] of [
    [ordinary, false],
    [secret, true],
  ]) {
    const fields = names.map((name) => `<label>${name}<input inputmode=numeric maxlength=6></label>`);
    await load(`${fields.join('')}<div><span>Shipping</span><input inputmode=numeric maxlength=4></div>`, 'web');
    const entries = (await snapshot()).payload.elements;
    assert.deepEqual(
      entries.filter((row) => row.sensitive).map((row) => row.name),
      sensitive ? names : []
    );
    assert.equal((await answer({ do: 'evaluate', text: '42' })).no, sensitive ? 'refused' : undefined);
  }
});

test('split digits and short numeric codes are secret, ordinary quantities are not', async () => {
  await load(
    `<p>Code</p><input inputmode=numeric maxlength=6 value=789012>
    <div>${[1, 2, 3, 4].map((i) => `<input maxlength=1 value=${i}>`).join('')}</div>
    <div><input inputmode=numeric maxlength=4 name=amount value=1500></div>`,
    'web'
  );
  const items = (await snapshot()).payload.elements.filter((row) => row.role === 'textbox');
  assert.equal(items.filter((row) => row.sensitive).length, 5);
  assert.equal(items.at(-1).value, '1500');
  await js(`document.querySelectorAll('input').forEach(e => e.value = '')`);
  assert.equal((await answer({ do: 'evaluate', text: '42' })).no, 'refused');
});

test('only web pictures cover unreadable frames, with a stable identity for each mask', async () => {
  const html = `<iframe src="${other}/other"></iframe><input type=password value=secret>`;
  for (const mode of [true, 'web']) {
    await load(html, mode);
    const { rects } = await ok({ do: 'masks' });
    assert.deepEqual(
      rects.map((r) => r.kind),
      mode === 'web' ? ['frame', 'field'] : ['field']
    );
    await js(`document.querySelector('input').style.marginLeft='10px'`);
    const next = (await ok({ do: 'masks' })).rects;
    assert.ok(rects.every((r, i) => r.key && r.key === next[i].key));
  }
});

test('picture masks follow filled fields and replacements without returning their values', async () => {
  await load(`<input type=password><input autocomplete=one-time-code style="position:fixed;top:35px;left:24px">`);
  await js(`const code = document.querySelector('[autocomplete]'); code.value='567812'; code.dispatchEvent(new Event('input'));`);
  const { rects } = await ok({ do: 'masks' });
  assert.equal(rects.length, 1);
  assert.equal(rects[0].x, 24);
  assert.equal(rects[0].y, 35);
  assert.ok(rects[0].height > 0);
  assert.doesNotMatch(JSON.stringify(rects), /567812/);
  await js(`document.body.innerHTML = '<input value=567812>'`);
  assert.equal((await ok({ do: 'masks' })).rects.length, 1);
});

test('a remembered numeric code is redacted even when returned as a number', async () => {
  await load('<input autocomplete=one-time-code>', true);
  await js(`const field = document.querySelector('input'); field.value = '524631';
    field.dispatchEvent(new Event('change')); field.remove()`);
  assert.equal(await ok({ do: 'evaluate', text: '524631' }), '[REDACTED]');
});

test('a hidden input needs a credential name, not just a token or a long number', async () => {
  await load(
    `<input type=hidden name=csrf_token value=abc123><input type=hidden name=source value=web>
    <input type=hidden name=order value=1234567890123456><p>abc123 web 1234567890123456</p>`,
    'web'
  );
  assert.equal((await read()).payload.text, 'abc123 web 1234567890123456');
  assert.equal(await ok({ do: 'evaluate', text: '42' }), 42);
  for (const name of ['password', 'one-time-code', 'cardNumber']) {
    await load(`<input type=hidden name=${name} value=abc123><p>abc123</p>`, 'web');
    assert.equal((await read()).payload.text, '[REDACTED]');
    assert.equal((await answer({ do: 'evaluate', text: '42' })).no, 'refused');
  }
});

test('a label still protects input between requests', async () => {
  await load('<main></main>', true);
  await snapshot();
  await js(`document.body.innerHTML = '<label>One time code<input></label>'`);
  await js(`const field = document.querySelector('input'); field.value='438217';
    field.dispatchEvent(new Event('input')); field.remove()`);
  assert.equal(await ok({ do: 'evaluate', text: '"438217"' }), '[REDACTED]');
});

test('a late share protects existing fields, forgets them on disposal and restores the console', async () => {
  await load('<input type=password><p></p>');
  await js(`document.querySelector('input').value = 'before-sharing';
    window.before = console.log;
    window.startShare = () => (${script})({events:true, evaluate:false});
    window.ask = startShare();`);
  const first = await snapshot();
  assert.equal(first.payload.elements[0].filled, true);
  assert.equal((await ok({ do: 'masks' })).rects[0].kind, 'field');
  await js(`document.querySelector('p').textContent = document.querySelector('input').value;
    document.querySelector('input').remove(); console.log('before-sharing')`);
  const result = await answer({ do: 'read', kind: 'text' });
  assert.equal(result.ok.payload.text, '[REDACTED]');
  assert.equal(result.events[0].text, '[REDACTED]');
  await js('window.old = ask; ask.dispose(); ask.dispose()');
  assert.equal(await js('console.log === before'), true);
  assert.equal((await answer({ do: 'snapshot' })).no, 'gone');
  await js('window.ask = startShare()');
  assert.equal((await read()).payload.text, 'before-sharing');
  assert.equal((await answer({ do: 'call', snapshotId: first.snapshotId, ref: 'e1', name: 'connected' })).no, 'staleSnapshot');
  await js('window.replacement = console.log = () => {}; ask.dispose()');
  assert.equal(await js('console.log === replacement'), true);
});

test('the shared Servo entry cannot be replaced and stays inert after disposal', async () => {
  await load('<p>Today</p><div contenteditable role=textbox aria-label=Rich>there</div>');
  const rust = await readFile(new URL('../coy-engine/crates/coy-engine-host/src/agent/script.rs', import.meta.url), 'utf8');
  const template = rust.match(/pub fn start\(&self\)[\s\S]*?r#"([\s\S]*?)"#/)[1];
  const start = template
    .replaceAll('{{', '{')
    .replaceAll('}}', '}')
    .replaceAll('{origin}', JSON.stringify(main))
    .replaceAll('{name}', 'probe')
    .replaceAll('{secret}', 'key')
    .replaceAll('{web}', 'true')
    .replaceAll('{SOURCE}', () => script);
  await js(start);
  assert.equal(await js('Reflect.defineProperty(window, "probe", { value: null })'), false);
  assert.equal(await js('Reflect.set(window, "probe", null)'), false);
  const read = `probe('key', JSON.stringify({do:'read',kind:'text'}))`;
  assert.equal(JSON.parse(await js(read)).ok.payload.text, 'Today\n\nthere');
  const ask = async (request) => JSON.parse(await js(`probe('key', ${JSON.stringify(JSON.stringify(request))})`)).ok;
  const { snapshotId, payload } = await ask({ do: 'snapshot', mode: 'full' });
  const rich = { do: 'call', snapshotId, ref: payload.elements[0].ref, name: 'fill-ref', args: ['new'] };
  assert.match(JSON.stringify(await ask(rich)), /no editor for rich text/);
  await js(`window.saved = probe; probe('key', null)`);
  await js(start);
  assert.equal(await js(`saved === probe && ${read} === undefined`), true);
});

test('native console events are redacted without changing the console', async () => {
  await load('<input type=password value=hidden-word>');
  await js(`window.before = console.log; window.ask = (${script})({events:true,nativeConsole:true})`);
  assert.equal(await js('console.log === before'), true);
  await js(`ask.log('warn', 'hidden-word')`);
  assert.deepEqual((await answer({ do: 'read', kind: 'text' })).events, [{ kind: 'warning', text: '[REDACTED]' }]);
});

test('what is gone from a shared page is let go, and what is there stays watched', async () => {
  await load('<div id=first></div><div id=second></div>');
  await js(`for (const host of [first, second]) host.attachShadow({mode:'open'}).innerHTML = '<input type=password>';
    window.let = [];
    const remove = EventTarget.prototype.removeEventListener;
    EventTarget.prototype.removeEventListener = function (...args) { window.let.push(this); return remove.apply(this, args); };
    window.gone = first.shadowRoot;
    window.ask = (${script})({events:true, evaluate:false});`);
  await snapshot();
  assert.equal(await js('window.let.length'), 0);
  await js('first.remove()');
  await snapshot();
  assert.equal(await js('window.let.length > 0 && window.let.every((root) => root === gone)'), true);
  await js(`const field = second.shadowRoot.querySelector('input'); field.value = 'typed-later'; field.dispatchEvent(new Event('input'));
    field.remove(); document.body.append('typed-later')`);
  assert.equal((await read()).payload.text, '[REDACTED]');
  await js('ask.dispose()');
  assert.equal(await js('window.let.includes(document) && window.let.includes(second.shadowRoot)'), true);
});
