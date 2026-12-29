// Packed beside make(), in a closure in the top document's isolated world.
const api = globalThis.browser ?? chrome;
const listen = (target, name, handler, signal) =>
  EventTarget.prototype.addEventListener.call(target, name, handler, { capture: true, signal });
const matches = (el, selector) => Element.prototype.matches.call(el, selector);
const closest = (el, selector) => Element.prototype.closest.call(el, selector);

function target(point) {
  let doc = document;
  let { x, y } = point ?? {};
  for (;;) {
    let el = point ? Document.prototype.elementFromPoint.call(doc, x, y) : doc.activeElement;
    while (el?.shadowRoot) {
      const inner = point ? el.shadowRoot.elementFromPoint(x, y) : el.shadowRoot.activeElement;
      if (!inner || el === inner) break;
      el = inner;
    }
    if (!el) return {};
    if (!matches(el, 'frame,iframe')) return { el, doc, x, y };
    if (point) {
      const rect = el.getBoundingClientRect();
      const css = getComputedStyle(el);
      x -= rect.left + el.clientLeft + (Number.parseFloat(css.paddingLeft) || 0);
      y -= rect.top + el.clientTop + (Number.parseFloat(css.paddingTop) || 0);
    }
    doc = el.contentDocument;
    if (!doc) return {};
  }
}

/** Where a longer text of a person's stands. Sites put values into single line fields themselves, so those say nothing. */
const isLong = (el) => matches(el, 'textarea') || el.isContentEditable === true;
const holds = (el) => el.isConnected && !!(matches(el, 'textarea') ? el.value : el.textContent).trim();

function watch(signal, person, wrote) {
  const roots = new WeakSet();
  const input = (event) => {
    if (!event.isTrusted) return;
    if (event.type === 'input') wrote(event.composedPath()[0]);
    else person(event.type.startsWith('key') ? 'key' : 'pointer');
  };
  function discover(root, initial) {
    if (!root || roots.has(root)) return;
    roots.add(root);
    if (root.nodeType === 9) {
      for (const name of ['keydown', 'keyup', 'pointerdown', 'pointerup', 'wheel', 'input'])
        listen(root.defaultView, name, input, signal);
    }
    listen(
      root,
      'load',
      (event) => {
        if (event.target?.nodeType === 1 && matches(event.target, 'iframe,frame'))
          discover(event.target.contentDocument, true);
      },
      signal
    );
    function scan(node, first) {
      if (node.shadowRoot) discover(node.shadowRoot, first);
      if (matches(node, 'iframe,frame')) discover(node.contentDocument, first);
      if (!first) return;
      if (matches(node, 'textarea') && node.value !== node.defaultValue) wrote(node);
    }
    const each = (parent, first) => {
      const proto =
        parent.nodeType === 9
          ? Document.prototype
          : parent.nodeType === 11
            ? DocumentFragment.prototype
            : Element.prototype;
      const nodes = proto.querySelectorAll.call(parent, '*');
      for (const el of nodes) scan(el, first);
    };
    each(root, initial);
    const observer = new MutationObserver((records) => {
      for (const record of records)
        for (const el of record.addedNodes)
          if (el.nodeType === 1) {
            scan(el, false);
            each(el, false);
          }
    });
    observer.observe(root, { childList: true, subtree: true });
    signal.addEventListener('abort', () => observer.disconnect(), { once: true });
  }
  discover(document, true);
}

function install(origin, token) {
  if (window !== top || location.origin !== origin || globalThis.origin !== origin) return null;
  const agent = make({ isolated: true, evaluate: false, web: true, events: true, nativeConsole: true });
  const ask = (request) => JSON.parse(agent(JSON.stringify(request)));
  // The tab title and address can repeat a field too. Never forward the browser's raw strings.
  function metadata() {
    const { url, title } = ask({ do: 'read', kind: 'text', options: { selector: ':not(*)' } }).ok.payload;
    return {
      url,
      redacted: url !== location.href,
      title: title.slice(0, 512),
      visible: !document.hidden,
      loading: document.readyState !== 'complete',
    };
  }
  if (!token) {
    try {
      return metadata();
    } finally {
      agent.dispose();
    }
  }
  const abort = new AbortController();
  const theirs = new Set();
  let editing = false,
    focus = null,
    held = 0;
  const port = api.runtime.connect({ name: `page:${token}` });
  function dispose() {
    if (abort.signal.aborted) return;
    abort.abort();
    agent.dispose();
    port.disconnect();
    if (globalThis.coyPage?.token === token) delete globalThis.coyPage;
  }
  port.onDisconnect.addListener(dispose);
  listen(window, 'pagehide', dispose, abort.signal);
  let checkedAddress = location.href;
  const valid = () => !abort.signal.aborted && location.origin === origin && globalThis.origin === origin;
  const unchanged = () => valid() && checkedAddress === location.href;
  const busy = () => Date.now() < held;
  function person(reason) {
    focus = null;
    held = Date.now() + 1000;
    port.postMessage({ reason });
  }
  function select(el) {
    const doc = el.ownerDocument;
    if (matches(el, 'input')) HTMLInputElement.prototype.select.call(el);
    else if (matches(el, 'textarea')) HTMLTextAreaElement.prototype.select.call(el);
    else {
      const range = Document.prototype.createRange.call(doc);
      range.selectNodeContents(el);
      const selection = Document.prototype.getSelection.call(doc);
      selection.removeAllRanges();
      selection.addRange(range);
    }
  }
  function replace(el, text, progress) {
    if (!el || target().el !== el || !el.isConnected || el.readOnly || el.disabled) return false;
    select(el);
    if (!unchanged() || busy() || target().el !== el || !el.isConnected) return false;
    if (progress && progress.count === 2) progress.completedSteps = 1;
    editing = true;
    try {
      return Document.prototype.execCommand.call(el.ownerDocument, 'insertText', false, text);
    } finally {
      editing = false;
    }
  }
  function prepare(request) {
    focus = null;
    const probe = ask({ ...request, name: 'approval-inspect', args: [] });
    if (!probe.ok) return probe;
    if (probe.ok.sensitive) return { ok: { error: 'Cannot edit this field' } };
    const reply = ask({ ...request, name: 'focus-ref', args: [] });
    if (!reply.ok || reply.ok.error) return reply;
    const el = target().el;
    // focus() can run a page handler that puts the caret somewhere else.
    const key = ask({ ...request, name: 'approval-inspect', args: [] }).ok?.elementKey;
    const actual = ask({ do: 'run', name: 'approval-inspect', args: [[{ useActive: true }]] }).ok?.[0];
    if (!el || !key || key !== actual?.elementKey || busy() || actual.sensitive || reply.ok.sensitive)
      return { ok: { error: 'Cannot edit this field' } };
    const rich = el.isContentEditable;
    if (
      !rich &&
      !matches(
        el,
        'textarea,input:is([type=text],[type=search],[type=email],[type=url],[type=tel],[type=number],:not([type]))'
      )
    )
      return { ok: { error: 'Expected a text field' } };
    if (request.name === 'fill-ref' && !rich) {
      if (!replace(el, request.args[0])) return { ok: { error: 'The field did not accept text' } };
      return { ok: { sensitive: false } };
    }
    focus = { el, request, rich };
    return rich ? { ok: { contentEditable: true, unchanged: true, sensitive: false } } : reply;
  }
  /** A link out of the page, or a reset, takes the person's text along. What is sent waits for them in Coy, and a link into a new tab leaves it. */
  function loses(el) {
    const control = closest(el, 'a[href],area[href],button,input');
    if (!control) return false;
    const goes = matches(
      control,
      'a[href]:not([href^="#"],[target=_blank]),area[href]:not([href^="#"],[target=_blank])'
    );
    return (goes || (control.form && control.type === 'reset')) && [...theirs].some(holds);
  }
  function click(action, progress) {
    const { point, guard } = action;
    const hit = target(point);
    const { el, x, y } = hit;
    const safe = () => {
      if (!el || !unchanged() || busy()) return false;
      const probe = ask(guard).ok;
      if (!probe || !(Math.abs(probe.x - point.x) < 0.5 && Math.abs(probe.y - point.y) < 0.5)) return false;
      if (target(probe).el !== el || target(point).el !== el || !el.isConnected || matches(el, ':disabled'))
        return false;
      const control = closest(el, 'a,button,input,area') ?? closest(el, 'label')?.control;
      if (control && matches(control, 'input[type=file]')) return false;
      return !loses(el);
    };
    const send = (kind, buttons) => {
      for (const prefix of ['pointer', 'mouse']) {
        if (!safe()) return false;
        const EventClass = prefix === 'pointer' ? PointerEvent : MouseEvent;
        const event = new EventClass(prefix + kind, {
          clientX: x,
          clientY: y,
          bubbles: true,
          cancelable: true,
          composed: true,
          buttons,
          button: 0,
          pointerType: 'mouse',
          isPrimary: true,
          pointerId: 1,
        });
        EventTarget.prototype.dispatchEvent.call(el, event);
        progress.mouseEvents++;
      }
      return true;
    };
    if (action.move) {
      if (!send('move', 0)) return false;
      if (action.count === 3) progress.completedSteps++;
    }
    if (!send('down', 1)) return false;
    if (action.count > 1) progress.completedSteps++;
    if (!send('up', 0) || !safe()) return false;
    // An SVG child has no click method. Only its enclosing HTML control can take the click.
    const control = el.namespaceURI === 'http://www.w3.org/1999/xhtml' ? el : closest(el, 'button,a');
    if (control?.namespaceURI !== 'http://www.w3.org/1999/xhtml') return false;
    HTMLElement.prototype.click.call(control);
    progress.mouseEvents++;
    return true;
  }
  function act(action) {
    const start = performance.now();
    const progress = { count: action.count, completedSteps: 0, mouseEvents: 0 };
    const saved = focus;
    focus = null;
    let outcome = 'cancelled';
    const hit = action.point && target(action.point).el;
    if (hit && loses(hit)) return { no: 'typed' };
    if (action.point) outcome = click(action, progress) ? 'completed' : 'hitGuard';
    else if (saved && (action.count === 2 || saved.rich) && !busy()) {
      const check = ask({ ...saved.request, name: 'approval-inspect', args: [] }).ok;
      if (check && !check.sensitive && replace(saved.el, action.text, progress)) outcome = 'completed';
    }
    if (busy()) outcome = 'userInput';
    return {
      ok: {
        outcome,
        completedSteps: outcome === 'completed' ? action.count : progress.completedSteps,
        timing: { inputMs: performance.now() - start, keyEvents: 0, mouseEvents: progress.mouseEvents },
      },
    };
  }
  function run(request) {
    if (!valid()) return null;
    if (request.do === 'end') {
      dispose();
      return null;
    }
    if (request.do === 'info') {
      checkedAddress = location.href;
      return metadata();
    }
    if (!unchanged()) return null;
    if (request.do === 'batch') return act(request.action);
    if (request.do === 'leave') {
      if (busy()) return { no: 'userInput' };
      return [...theirs].some(holds) ? { no: 'typed' } : { ok: {} };
    }
    if (request.do === 'stop') {
      if (busy()) return { no: 'userInput' };
      window.stop();
      return { ok: {} };
    }
    if (request.do === 'snapshot') focus = null;
    if (request.do === 'call' || request.do === 'run') {
      if (busy()) return { no: 'userInput' };
      if (request.do === 'call' && ['focus-ref', 'fill-ref'].includes(request.name)) return prepare(request);
    }
    return ask(request);
  }
  try {
    watch(abort.signal, person, (el) => {
      if (!editing && el?.nodeType === 1 && isLong(el)) theirs.add(el);
    });
    globalThis.coyPage = { token, run };
    return run({ do: 'info' });
  } catch (error) {
    dispose();
    throw error;
  }
}
Object.defineProperty(globalThis, 'coyInstall', { value: install, configurable: true });
