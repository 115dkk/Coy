// The chrome window owns the widget. Gecko routes its events to the focused frame, including frames in a different process.
const control = 1;
const shift = 4;
const modifiers = [[control, 'Control'], [2, 'Alt'], [shift, 'Shift'], [8, 'Meta']];
const buttons = [1, 4, 2, 8, 16];

function mouseModifiers(bits) {
  // nsIDOMWindowUtils numbers Alt and Control in the opposite order.
  return ((bits & 1) << 1) | ((bits & 2) >> 1) | (bits & 12);
}

const plain = 'text/plain';
const globalClipboard = Ci.nsIClipboard.kGlobalClipboard;

function transferable() {
  const data = Cc['@mozilla.org/widget/transferable;1'].createInstance(Ci.nsITransferable);
  data.init(null);
  data.addDataFlavor(plain);
  return data;
}

// The headless widget uses an in-memory clipboard on both platforms. Never bridge the system clipboard.
function clipboard() {
  if (!Cc['@mozilla.org/gfx/info;1'].getService(Ci.nsIGfxInfo).isHeadless) throw new Error('Expected a headless widget');
  return Services.clipboard;
}

// There is one headless clipboard for the entire process. A later paste must not look like the result of a copy.
let pendingCopy = null;
let copySession = 0;

function stopCopy() {
  copySession++;
  if (!pendingCopy) return;
  pendingCopy.page.win.clearTimeout(pendingCopy.timer);
  pendingCopy = null;
}

function watchCopy(page, command = false) {
  if (!page.input.focused || !page.visible) return;
  if (pendingCopy?.page === page) pendingCopy.finish?.();
  else if (pendingCopy) stopCopy();
  const session = copySession;
  const source = clipboard();
  const before = source.getDataSnapshotSync([plain], globalClipboard);
  const document = page.browser.browsingContext.currentWindowGlobal;
  // Copy and cut finish asynchronously in content. A snapshot becomes invalid even if the new text equals the old text.
  const request = { page, timer: null, finish };
  pendingCopy = request;
  const until = Date.now() + (command ? 1024 : Services.prefs.getIntPref('dom.user_activation.transient.timeout', 5000));
  function check(delay) {
    if (pendingCopy !== request) return;
    if (before.valid && Date.now() < until) {
      request.timer = page.win.setTimeout(() => check(Math.min(256, delay * 2)), delay);
      return;
    }
    finish();
  }
  async function finish() {
    page.win.clearTimeout(request.timer);
    request.finish = null;
    try {
      if (before.valid || !source.hasDataMatchingFlavors([plain], globalClipboard)) return;
      // Take the text before the next key can replace it, but do not send it until Gecko confirms the gesture.
      const data = transferable();
      source.getData(data, globalClipboard);
      const result = {};
      data.getTransferData(plain, result);
      const text = result.value.QueryInterface(Ci.nsISupportsString).data;
      if (!command && !await document.getActor('CoyPage').sendQuery('gesture')) return;
      if (session !== copySession || !page.input.focused || !page.visible || !document.isCurrentGlobal) return;
      if (Services.focus.activeWindow !== page.win) return;
      if (text.length <= 900 * 1024 && new TextEncoder().encode(text).length <= 900 * 1024) page.send('copied', { text: text.toWellFormed() });
    } catch {
      // The document or the clipboard may have changed while the query was in flight.
    } finally {
      if (pendingCopy === request) pendingCopy = null;
    }
  }
  check(4);
}

function paste(win, text) {
  stopCopy();
  const data = transferable();
  const value = Cc['@mozilla.org/supports-string;1'].createInstance(Ci.nsISupportsString);
  value.data = text;
  data.setTransferData(plain, value);
  clipboard().setData(data, null, globalClipboard);
  // pasteTransferable does not populate clipboardData for text inputs. Use the same command as a native paste instead.
  win.windowUtils.sendContentCommandEvent('paste');
}

function compose(tip, text, selection) {
  if (!text) {
    if (tip.hasComposition) tip.cancelComposition();
    return;
  }
  const [anchor, focus] = (selection ?? [text.length, text.length]).map(n => Math.max(0, Math.min(n, text.length)));
  const start = Math.min(anchor, focus);
  const end = Math.max(anchor, focus);
  tip.setPendingCompositionString(text);
  if (start === end) {
    tip.appendClauseToPendingComposition(text.length, tip.ATTR_RAW_CLAUSE);
  } else {
    if (start) tip.appendClauseToPendingComposition(start, tip.ATTR_RAW_CLAUSE);
    tip.appendClauseToPendingComposition(end - start, tip.ATTR_SELECTED_RAW_CLAUSE);
    if (end < text.length) tip.appendClauseToPendingComposition(text.length - end, tip.ATTR_RAW_CLAUSE);
  }
  tip.setCaretInPendingComposition(focus);
  tip.flushPendingComposition();
}

export class Input {
  constructor(page) {
    this.page = page;
    this.buttons = 0;
    this.held = new Map();
    this.focused = false;
    this.caret = null;
    // What has come since this window became the active one, until its page knows of it.
    this.behind = null;
    this.tip = Cc['@mozilla.org/text-input-processor;1'].createInstance(Ci.nsITextInputProcessor);
    this.notify = (tip, event) => {
      if (event.type === 'request-to-commit') tip.commitComposition();
      else if (event.type === 'request-to-cancel') tip.cancelComposition();
      else if (event.type === 'notify-end-input-transaction') this.attached = false;
      else if (event.type === 'notify-blur') this.reportCaret(null);
      else this.queueCaret();
      return true;
    };
    this.attach();
  }

  attach() {
    // On Linux the headless widget has no GTK key bindings. This transaction uses Gecko's built-in platform bindings
    // for word movement, deletion and selection. The page still gets the key first and may prevent its default action.
    if (!this.attached) this.attached = this.tip.beginInputTransactionForTests(this.page.win, this.notify);
    return this.attached;
  }

  stopCopy() {
    if (pendingCopy?.page === this.page) stopCopy();
  }

  focus(on) {
    const { win, browser } = this.page;
    const comes = on && !(this.focused && Services.focus.activeWindow === win);
    // Whoever leaves takes nothing along: what was typed for this page is given to it first.
    if (!on) this.catchUp();
    this.focused = on;
    if (on) {
      if (pendingCopy && pendingCopy.page !== this.page) stopCopy();
      this.attach();
      win.focus();
      browser.focus();
      this.queueCaret();
      if (comes) this.settle();
    } else {
      this.stopCopy();
      this.buttons = 0;
      this.held.clear();
      if (this.tip.hasComposition) this.tip.commitComposition();
      browser.blur();
      this.reportCaret(null);
    }
  }

  pointer({ kind, x, y, button = 0, clicks, modifiers: bits, agent, number }) {
    if (kind === 'down') {
      if (!this.focused) this.focus(true);
      if (!agent) watchCopy(this.page);
      this.buttons |= buttons[button];
    } else if (kind === 'up') {
      this.buttons &= ~buttons[button];
    }
    const clickCount = kind === 'move' ? 0 : Math.max(1, Math.min(3, clicks || 1));
    const event = { button: kind === 'move' ? 0 : button, buttons: this.buttons, clickCount, modifiers: mouseModifiers(bits) };
    const { win, scale } = this.page;
    x *= scale;
    y *= scale;
    // APZ hits the surface of an out-of-process frame. Synchronous dispatch
    // would send the event to the iframe element in its parent instead.
    const options = { isAsyncEnabled: true };
    const { page } = this;
    win.synthesizeMouseEvent(`mouse${kind}`, x, y, event, options, number ? () => page.send('handled', { number }) : undefined);
    if (button === 2 && kind === (Services.appinfo.OS === 'WINNT' ? 'up' : 'down')) {
      win.synthesizeMouseEvent('contextmenu', x, y, { ...event, clickCount: 0 }, options);
    }
  }

  key({ down, key, text, modifiers: bits, agent }) {
    const letter = key.toLowerCase();
    if (key === 'Paste' || (letter === 'v' && (bits & ~shift) === control) || (key === 'Insert' && bits === shift)) return;
    if (key === 'Copy' || key === 'Cut') {
      if (down) this.edit(letter);
      return;
    }
    if (!this.attach()) return false;
    const { win } = this.page;
    const tip = this.tip;
    // TIP ignores the KeyboardEvent modifier flags. Reconcile its state with each wire event, even after a lost keyup.
    for (const [bit, name] of modifiers) {
      const active = !!(bits & bit);
      if (key === name || active === tip.getModifierState(name)) continue;
      const event = new win.KeyboardEvent('', { key: name, code: tip.computeCodeValueOfNonPrintableKey(name) });
      tip[active ? 'keydown' : 'keyup'](event, tip.KEY_DONT_DISPATCH_MODIFIER_KEY_EVENT);
    }
    const character = Array.from(key).length === 1;
    const namedCode = character ? '' : tip.computeCodeValueOfNonPrintableKey(key);
    // Unknown toolkit names must not be inserted literally or rejected by TIP as invalid named keys.
    const typed = !namedCode && text && !/[\x00-\x1f\x7f]/.test(text) ? text : '';
    const value = typed || (character || namedCode ? key : 'Unidentified');
    const code = character ? tip.guessCodeValueOfPrintableKeyInUSEnglishKeyboardLayout(key) : namedCode;
    const keyCode = character ? tip.guessKeyCodeValueOfPrintableKeyInUSEnglishKeyboardLayout(key) : 0;
    const repeat = down && this.held.has(key);
    const init = { key: value, code, keyCode, repeat };
    const flags = character || typed ? tip.KEY_FORCE_PRINTABLE_KEY : tip.KEY_NON_PRINTABLE_KEY;
    if (down) {
      this.held.set(key, { init, flags });
      if (!agent) watchCopy(this.page, (bits === control && ['c', 'x', 'insert'].includes(letter)) || (bits === shift && key === 'Delete'));
      tip.keydown(new win.KeyboardEvent('', init), flags);
    } else {
      const held = this.held.get(key) ?? { init, flags };
      this.held.delete(key);
      tip.keyup(new win.KeyboardEvent('', { ...held.init, repeat: false }), held.flags);
    }
  }

  /**
   * The process of a page hears a moment later than this one that its window is the active one. A paste or a composition that arrives there before
   * is lost without a word, so everything waits until the page says that it has the focus.
   */
  async settle() {
    const behind = this.behind ??= [];
    const until = Date.now() + 300;
    const waits = () => this.page && this.behind === behind && Date.now() < until;
    while (waits()) {
      try {
        const document = Services.focus.focusedContentBrowsingContext?.currentWindowGlobal;
        const answer = document?.getActor('CoyPage').sendQuery('focused');
        // A process that is busy answers when it can, and nobody waits for that longer than for the rest.
        if (await Promise.race([answer, new Promise(done => this.page.win.setTimeout(done, until - Date.now()))])) break;
      } catch {
        // The document is on its way out, or is one that has no actor.
      }
      if (waits()) await new Promise(done => this.page.win.setTimeout(done, 8));
    }
    if (this.behind === behind) this.catchUp();
  }

  catchUp() {
    const { page, behind } = this;
    this.behind = null;
    for (const message of behind ?? []) {
      try {
        this.handle(message);
      } catch (error) {
        page.owner.fail(page.id, error);
      }
    }
  }

  // A second chrome window may have taken focus while this tab still has its caret.
  activate() {
    if (!this.page) return false;
    if (!this.focused || Services.focus.activeWindow !== this.page.win) this.focus(true);
    return Services.focus.activeWindow === this.page.win;
  }

  /**
   * Tells when the page has handled the agent's key of this number and all before it. A question takes the way of a key and arrives after it. One is on
   * its way at a time, however many keys come meanwhile.
   */
  async typed(number) {
    const asks = this.last !== undefined;
    this.last = number;
    if (asks) return;
    for (let asked; this.page && asked !== this.last;) {
      asked = this.last;
      try {
        // The keys go to the document that has the focus, which can be one of another site inside the page.
        const top = this.page.browser.browsingContext;
        const focused = Services.focus.focusedContentBrowsingContext;
        await (focused?.top === top ? focused : top).currentWindowGlobal.getActor('CoyPage').sendQuery('typed');
      } catch {
        // The document is gone, or is one that has no actor. It handles no more.
      }
      this.page?.send('typed', { number: asked });
    }
    this.last = undefined;
  }

  edit(edit) {
    this.handle({ type: 'edit', edit });
  }

  command(edit) {
    const { win } = this.page;
    if (edit === 'selectAll') {
      win.document.commandDispatcher.getControllerForCommand('cmd_selectAll')?.doCommand('cmd_selectAll');
    } else if (edit === 'cut' || edit === 'copy') {
      watchCopy(this.page, true);
      win.windowUtils.sendContentCommandEvent(edit);
    }
  }

  queueCaret() {
    if (!this.focused || this.queued) return;
    this.queued = true;
    Services.tm.dispatchToMainThread(() => {
      this.queued = false;
      if (!this.focused || !this.page?.visible) return;
      const { win } = this.page;
      const utils = win.windowUtils;
      if (utils.IMEStatus === utils.IME_STATUS_DISABLED) return this.reportCaret(null);
      // BrowserParent translates the focused process's cached rect to the chrome widget, in device pixels.
      const selection = utils.sendQueryContentEvent(utils.QUERY_SELECTED_TEXT, 0, 0, 0, 0);
      if (!selection.succeeded || selection.notFound) return this.reportCaret(null);
      const offset = selection.offset + (selection.reversed ? 0 : selection.text.length);
      const rect = utils.sendQueryContentEvent(utils.QUERY_CARET_RECT, offset, 0, 0, 0);
      if (!rect.succeeded) return this.reportCaret(null);
      const scale = this.page.scale;
      this.reportCaret({ x: rect.left / scale, y: rect.top / scale, width: rect.width / scale, height: rect.height / scale });
    });
  }

  reportCaret(rect) {
    if (!this.page || JSON.stringify(rect) === JSON.stringify(this.caret)) return;
    this.caret = rect;
    this.page.send('caret', rect ?? {});
  }

  handle(message) {
    if (!this.page) return;
    if (this.behind && message.type !== 'focus') return void this.behind.push(message);
    const { win, scale } = this.page;
    const { x, y, dx, dy, text } = message;
    if (['key', 'compose', 'commit', 'paste', 'edit'].includes(message.type)) {
      if (!this.activate()) return;
      if (this.behind) return void this.behind.push(message);
    }
    switch (message.type) {
      case 'focus': return this.focus(message.on);
      case 'pointer':
        this.page.frames?.input();
        return this.pointer(message);
      case 'wheel':
        this.page.frames?.input();
        return win.windowUtils.sendWheelEvent(x * scale, y * scale, dx * scale, dy * scale, 0,
          win.WheelEvent.DOM_DELTA_PIXEL, mouseModifiers(message.modifiers), 0, 0, 0);
      case 'key':
        if (message.down) this.page.frames?.keyInput();
        // What could not be sent, the page has not handled.
        if (this.key(message) !== false && message.number) this.typed(message.number);
        return;
      case 'compose':
        if (this.attach()) compose(this.tip, text, message.selection);
        break;
      case 'commit':
        if (!this.attach()) return;
        if (this.tip.hasComposition) {
          if (text) this.tip.commitCompositionWith(text);
          else this.tip.cancelComposition();
        } else if (text) {
          // A direct commit has no preedit. Do not invent another compositionstart and compositionend.
          win.windowUtils.sendContentCommandEvent('insertText', null, text);
        }
        break;
      case 'edit': return this.command(message.edit);
      case 'paste':
        paste(win, text);
        break;
    }
  }

  close() {
    if (!this.page) return;
    this.stopCopy();
    this.behind = null;
    this.focused = false;
    this.page = null;
    if (this.tip.hasComposition) this.tip.cancelComposition();
    this.tip = null;
  }
}
