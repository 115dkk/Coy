// What an engine in a tab of Coy's has to do: frames and how long one takes, rest, a composed syllable, a press, a clip with H.264 and AAC.
window.trial = async () => {
  const at = env('TRIAL_AT');
  const part = (list, share) => Number([...list].sort((a, b) => a - b)[Math.floor(list.length * share)].toFixed(1));
  const utils = window.windowUtils;
  let paints = 0;
  window.addEventListener('MozAfterPaint', () => paints++);

  await go(`${at}still.html`);
  await wait(1000);
  paints = 0;
  await wait(2000);
  say('paints of a page at rest in 2 s', paints);

  await go(`${at}long.html`);
  await wait(1000);
  const context = pen();
  const { width, height } = context.canvas;
  const [drawn, read, shared] = [[], [], new Uint8Array(width * height * 4)];
  for (let i = 0; i < 120; i++) {
    utils.sendWheelEvent(600, 400, 0, 60, 0, WheelEvent.DOM_DELTA_PIXEL, 0, 0, 0, 0);
    await new Promise((done) => requestAnimationFrame(done));
    const start = performance.now();
    grab(context);
    const between = performance.now();
    shared.set(context.getImageData(0, 0, width, height).data);
    drawn.push(between - start);
    read.push(performance.now() - between);
  }
  say(`ms for a frame of ${width} x ${height}, half and 95 of 100`, { drawn: [part(drawn, 0.5), part(drawn, 0.95)], read: [part(read, 0.5), part(read, 0.95)] });
  await picture('long');

  await go(`${at}type.html`);
  page().focus();
  await wait(500);
  const press = (x, y) => {
    for (const type of ['mousemove', 'mousedown', 'mouseup']) {
      const clickCount = type === 'mousemove' ? 0 : 1;
      window.synthesizeMouseEvent(type, x, y, { button: 0, buttons: type === 'mousedown' ? 1 : 0, clickCount }, {});
    }
  };
  press(100, 60);
  await wait(400);
  const method = Cc['@mozilla.org/text-input-processor;1'].createInstance(Ci.nsITextInputProcessor);
  const begun = method.beginInputTransaction(window, () => true);
  for (const text of ['ㅎ', '하', '한']) {
    method.setPendingCompositionString(text);
    method.appendClauseToPendingComposition(text.length, method.ATTR_RAW_CLAUSE);
    method.setCaretInPendingComposition(text.length);
    method.flushPendingComposition();
    await wait(120);
  }
  const caret = utils.sendQueryContentEvent(utils.QUERY_CARET_RECT, 1, 0, 0, 0);
  await picture('composed');
  method.commitCompositionWith('한');
  press(100, 325);
  await wait(400);
  say('typed and pressed', { begun, caret: caret.succeeded && [caret.left, caret.top, caret.width, caret.height], page: page().contentTitle });
  await picture('typed');

  await go(`${at}clip.html`);
  await wait(6000);
  say('clip', page().contentTitle);
  await picture('clip');

  const info = await ChromeUtils.requestProcInfo();
  const size = (bytes) => Math.round(bytes / 1048576);
  say('memory in MB', { parent: size(info.memory), children: info.children.map((child) => [child.type, size(child.memory)]) });
};
