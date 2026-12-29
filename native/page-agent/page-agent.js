(function make(options) {
  // biome-ignore lint/suspicious/noRedundantUseStrict: The engines install this expression as a classic script.
  'use strict';
  const allowed = options != null && options.evaluate === true;
  const noEditor = options != null && options.noEditor === true;
  const bind = (fn) => fn && Function.prototype.call.bind(fn);
  const { parse, stringify } = JSON;
  const { keys, create, getOwnPropertyDescriptor, getPrototypeOf: prototypeOf } = Object;
  const { isArray } = Array;
  const { min, max, round, floor, random } = Math;
  const { isFinite: finite, isInteger } = Number;
  // Firefox content scripts see the page's window through Xrays, which hide some built-in methods.
  const realm = options?.isolated ? globalThis : window;
  const {
    String: str,
    RegExp: Pattern,
    URL,
    WeakMap: WeakTable,
    MutationObserver,
    Event,
    InputEvent,
    Function: Compile,
    parseFloat: decimal,
    decodeURIComponent: decode,
  } = realm;
  const now = performance.now.bind(performance);
  const push = bind(Array.prototype.push);
  const pop = bind(Array.prototype.pop);
  const join = bind(Array.prototype.join);
  const sort = bind(Array.prototype.sort);
  const index = bind(Array.prototype.indexOf);
  const take = bind(Array.prototype.slice);
  const get = bind(WeakTable.prototype.get);
  const put = bind(WeakTable.prototype.set);
  const drop = bind(WeakTable.prototype.delete);
  const lower = bind(str.prototype.toLowerCase);
  const slice = bind(str.prototype.slice);
  const trim = bind(str.prototype.trim);
  const replace = bind(str.prototype.replace);
  const split = bind(str.prototype.split);
  const locate = bind(str.prototype.indexOf);
  const code = bind(str.prototype.charCodeAt);
  const exec = bind(Pattern.prototype.exec);
  const test = (pattern, value) => exec(pattern, value) !== null;
  const own = bind(Object.prototype.hasOwnProperty);
  const invoke = Reflect.apply;
  const then = bind(realm.Promise.prototype.then);
  const add = bind(EventTarget.prototype.addEventListener);
  const remove = bind(EventTarget.prototype.removeEventListener);
  const disconnect = MutationObserver && bind(MutationObserver.prototype.disconnect);
  // What ends with the share: of the whole page, and of each document and shadow tree in it, which can be gone long before.
  const ends = !allowed && options?.events === true;
  const cleanup = [];
  let kept = [];
  let disposed = false;
  function listen(target, name, handler, capture = false, list = cleanup) {
    add(target, name, handler, capture);
    if (ends) push(list, () => remove(target, name, handler, capture));
  }
  function end(list) {
    while (list.length) {
      try {
        pop(list)();
      } catch {
        // A frame may no longer have a window.
      }
    }
  }
  const dispatch = bind(EventTarget.prototype.dispatchEvent);
  const observe = MutationObserver && bind(MutationObserver.prototype.observe);
  const records = MutationObserver && bind(MutationObserver.prototype.takeRecords);
  const makeWalker = bind(Document.prototype.createTreeWalker);
  const nextNode = bind(window.TreeWalker?.prototype.nextNode);
  const fontEach = bind(window.FontFaceSet?.prototype.forEach);
  const assignedNodes = bind(window.HTMLSlotElement?.prototype.assignedNodes);
  const makeRange = bind(Document.prototype.createRange);
  const selectContents = bind(window.Range?.prototype.selectNodeContents);
  const selectionOf = bind(Document.prototype.getSelection);
  const clearRanges = bind(window.Selection?.prototype.removeAllRanges);
  const addRange = bind(window.Selection?.prototype.addRange);
  const param = bind(window.URLSearchParams?.prototype.get);
  const queryDoc = bind(Document.prototype.querySelectorAll);
  const queryFragment = bind(DocumentFragment.prototype.querySelectorAll);
  const queryElement = bind(Element.prototype.querySelectorAll);
  const byDocId = bind(Document.prototype.getElementById);
  const byShadowId = bind(DocumentFragment.prototype.getElementById);
  const rootNode = bind(Node.prototype.getRootNode);
  const attribute = bind(Element.prototype.getAttribute);
  const matches = bind(Element.prototype.matches);
  const closest = bind(Element.prototype.closest);
  const contains = bind(Node.prototype.contains);
  const box = bind(Element.prototype.getBoundingClientRect);
  const reveal = bind(Element.prototype.scrollIntoView);
  const move = bind(Element.prototype.scrollBy);
  const focus = bind(HTMLElement.prototype.focus);
  const click = bind(HTMLElement.prototype.click);
  const inputValue = getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
  const areaValue = getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value');
  const selectValue = getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value');
  const readInput = bind(inputValue?.get);
  const readArea = bind(areaValue?.get);
  const readSelect = bind(selectValue?.get);
  const inputSetter = bind(inputValue?.set);
  const areaSetter = bind(areaValue?.set);
  const hitDoc = bind(Document.prototype.elementFromPoint);
  const hitShadow = window.ShadowRoot && bind(ShadowRoot.prototype.elementFromPoint);
  const style = window.getComputedStyle.bind(window);
  const compact = (value, limit) => {
    const text = trim(replace(str(value == null ? '' : value), /\s+/g, ' '));
    return limit ? cut(text, limit) : text;
  };
  const attr = (el, key) => attribute(el, key) || '';
  const tag = (el) => el?.localName || '';
  const type = (el) => lower(str(el.type || attr(el, 'type') || 'text'));
  const rootOf = (el) => (rootNode ? rootNode(el) : el.ownerDocument);
  const byId = (root, id) => (root.nodeType === 9 ? byDocId(root, id) : byShadowId?.(root, id));
  const parent = (el) => el.assignedSlot || el.parentElement || rootOf(el).host;
  const frameOf = (doc) => (doc === document ? null : doc.defaultView?.frameElement);
  const above = (el) => parent(el) || frameOf(el.ownerDocument);
  const all = (root, selector) => {
    if (root.nodeType === 9) return queryDoc(root, selector);
    return root.nodeType === 11 ? queryFragment(root, selector) : queryElement(root, selector);
  };
  function cut(text, size) {
    if (text.length <= size) return text;
    const last = code(text, size - 1);
    return slice(text, 0, last >= 0xd800 && last <= 0xdbff ? size - 1 : size);
  }
  function bounded(n, fallback, low, high) {
    if (n == null) return fallback;
    if (!finite(n)) bad('Expected a number');
    return min(high, max(low, floor(n)));
  }
  const failure = {};
  function fail(no, why) {
    throw { failure, no, why };
  }
  function bad(why) {
    fail('badRequest', why);
  }
  function string(value) {
    if (typeof value !== 'string') bad('Expected a string');
    return value;
  }
  function child(frame) {
    try {
      return frame.contentDocument;
    } catch {
      return null;
    }
  }
  function live(el) {
    while (el) {
      if (el.isConnected === false) return false;
      const doc = el.ownerDocument;
      if (doc === document) return true;
      el = frameOf(doc);
      if (!el || child(el) !== doc) return false;
    }
    return false;
  }
  const token = `${Date.now()}-${floor(random() * 1e12)}`;
  const ids = new WeakTable();
  const identities = new WeakTable();
  let nextRef = 0;
  let nextKey = 0;
  let generation = 0;
  let current = '';
  let refs = create(null);
  function remember(el) {
    if (!get(ids, el)) put(ids, el, `e${++nextRef}`);
    const ref = get(ids, el);
    refs[ref] = el;
    return ref;
  }
  function identity(el) {
    if (!get(identities, el)) put(identities, el, `${token}:n${++nextKey}`);
    return get(identities, el);
  }
  function check(id) {
    if (!current || id !== current) fail('staleSnapshot', 'Take a new snapshot');
  }
  function resolve(ref) {
    const el = refs[string(ref)];
    if (!el) fail('staleSnapshot', 'Ref not in this snapshot');
    if (!live(el)) fail('gone', 'The element left its document');
    return el;
  }

  const marked = new WeakTable();
  const credentials = new WeakTable();
  const secretAuto = /(?:^|\s)(?:current-password|new-password|one-time-code|cc-(?:number|csc|exp|exp-month|exp-year))(?:\s|$)/i;
  const credentialAuto = /(?:^|\s)(?:current-password|new-password|one-time-code)(?:\s|$)/i;
  const secretName =
    /password|passwd|pwd|passcode|secret|token|(?:api|private)[-_\s]?key|cvv|cvc|csc|(?:credit[-_\s]?)?card[-_\s]?(?:num|no|code)|cc[-_\s]?num/i;
  const shortName = /(?:^|[^a-z0-9])(?:otp|pin|ssn)(?:$|[^a-z0-9])/i;
  const credentialName = /password|passwd|pwd|passcode|2fa|mfa|(?:verification|auth|security)[-_\s]?code|one[-_\s]?time/i;
  const localName = /비밀\s*번호|패스워드|(?:보안|인증|확인)\s*(?:번호|코드)|카드\s*번호|パスワード|(?:認証|確認)コード|暗証番号|密码|密碼|验证码|驗證碼/;
  function namedCredential(label) {
    return test(shortName, label) || test(credentialName, label) || test(localName, label);
  }
  const fields =
    'input,textarea,select,[contenteditable],[role="textbox"],[role="searchbox"],[data-sensitive],[aria-secret],[autocomplete]:not(form)';
  let secrets;
  let recent = [];
  let credential = false;
  // A script installed earlier may still have a copy after the form is gone.
  let heldCredential = false;
  const creditAuto = /(?:^|\s)cc-number(?:\s|$)/i;
  const cardNumber = /(?:credit[-_\s]?)?card[-_\s]?(?:num|no)|cc[-_\s]?num/i;
  function checkEvaluation(ran = false) {
    const prefix = ran ? 'The script ran. Its result was kept back: ' : '';
    if (populated) fail('refused', `${prefix}A sensitive field is populated`);
    if (options?.web && credential) fail('refused', `${prefix}A credential field is present`);
    if (options?.web && heldCredential) fail('refused', `${prefix}A credential field held a value in this document`);
  }
  let populated = false;
  function secretHint(name, value) {
    if (name === 'type') return test(/^password$/i, value);
    if (name === 'autocomplete') return test(secretAuto, value);
    if (name === 'data-sensitive' || name === 'aria-secret') return value === 'true';
    if (name === 'style') return test(/text-security:\s*(disc|square|circle)/i, value);
    return test(/^(id|name|placeholder|aria-label|title)$/, name) && (test(secretName, value) || namedCredential(value));
  }
  function mark(el, name, value) {
    if (!value || !secretHint(name, value) || (!matches(el, fields) && name !== 'aria-secret' && name !== 'data-sensitive')) return;
    if (tag(el) === 'input' && type(el) === 'hidden' && name !== 'type' && name !== 'autocomplete' && name !== 'name' && name !== 'id') return;
    if (type(el) === 'hidden' && (name === 'name' || name === 'id') && !namedCredential(value) && !test(cardNumber, value)) return;
    put(marked, el, true);
    if ((name === 'type' && lower(value) === 'password') || (name === 'autocomplete' && test(credentialAuto, value))) put(credentials, el, true);
  }
  function fieldValue(el) {
    if (tag(el) === 'input') return readInput ? readInput(el) : el.value || '';
    if (tag(el) === 'textarea') return readArea ? readArea(el) : el.value || '';
    if (tag(el) === 'select') return readSelect ? readSelect(el) : el.value || '';
    return attr(el, 'aria-valuetext') || attr(el, 'aria-valuenow') || el.textContent || '';
  }
  const cardCodes = new WeakTable();
  const typed = new WeakTable();
  function protect(value, word = false) {
    if (!secrets || typeof value !== 'string' || !value) return;
    // What a field holds now is kept from the text as it stands, also where a longer secret begins with it.
    for (let i = 0; i < secrets.length; i++) {
      if (secrets[i].value !== value) continue;
      if (!word) secrets[i] = { value, word };
      return;
    }
    push(secrets, { value, word });
  }
  // One entry for each field while somebody types in it, so the beginnings of a secret do not hide the words of the page. Letters that are
  // taken away change nothing, and a secret of one field never stands for that of another.
  function rememberValue(el, value, word = false) {
    if (value.length < 4 && !word) return;
    const before = get(typed, el);
    if (before && before.word === word && index(recent, before) >= 0) {
      if (locate(before.value, value) === 0) return;
      if (locate(value, before.value) === 0) {
        before.value = value;
        return;
      }
    }
    for (let i = 0; i < recent.length; i++) if (recent[i].value === value && recent[i].word === word) return;
    const entry = { value, word };
    put(typed, el, entry);
    push(recent, entry);
    if (recent.length > 16) recent = take(recent, 1);
  }
  function remembered(value) {
    for (let i = 0; i < recent.length; i++) if (recent[i].value === value) return true;
    return false;
  }
  function splitCodes(root) {
    const boxes = all(root, 'input[maxlength="1"]');
    if (boxes.length < 4) return;
    // Wrappers and separators do not divide a code. Stop at the form so two forms cannot make one.
    const groups = new WeakTable();
    const visibleBoxes = [];
    const up = (el, node) => (el.form && !contains(el.form, node.parentNode) ? el.form : node.parentNode);
    for (let i = 0; i < boxes.length; i++) {
      const el = boxes[i];
      if (type(el) === 'hidden' || !visible(el, false)) continue;
      push(visibleBoxes, el);
      for (let node = up(el, el); node; node = up(el, node)) {
        if (!get(groups, node)) put(groups, node, { boxes: [], done: false });
        push(get(groups, node).boxes, el);
        if (node === el.form) break;
      }
    }
    for (let i = 0; i < visibleBoxes.length; i++) {
      const el = visibleBoxes[i];
      let node = up(el, el);
      while (node && get(groups, node).boxes.length < 4) node = node === el.form ? null : up(el, node);
      if (!node) continue;
      const group = get(groups, node);
      // A short final row can belong to the same code as a longer first row.
      if (group.done) continue;
      group.done = true;
      let value = '';
      for (let j = 0; j < group.boxes.length; j++) {
        put(credentials, group.boxes[j], true);
        value += fieldValue(group.boxes[j]);
      }
      if (value.length >= 4) {
        rememberValue(group.boxes[0], value);
        protect(value);
      }
    }
  }
  function codeField(el, label) {
    if (tag(el) !== 'input') return false;
    if (lower(attr(el, 'inputmode')) !== 'numeric' || !test(/^[4-8]$/, attr(el, 'maxlength'))) return false;
    const ordinary = /zip|postal|(?:post|country|area|product|item)[-_\s]?code|discount|coupon|promo|voucher|우편\s*번호|국가\s*번호|쿠폰|(?:할인|상품)\s*코드/i;
    const hint = /code|verification|인증|코드/i;
    if (test(ordinary, label)) return false;
    if (test(hint, label)) return true;
    for (const side of ['previousSibling', 'nextSibling']) {
      for (let node = el[side]; node; node = node[side]) {
        const text = compact(node.textContent, 160);
        if (!test(ordinary, text) && (test(hint, text) || test(shortName, text))) return true;
        if (text || node.nodeType === 1) break;
      }
    }
    return false;
  }
  function classify(el, hasLabels = true) {
    mark(el, 'type', attr(el, 'type'));
    mark(el, 'autocomplete', attr(el, 'autocomplete'));
    const raw = fieldValue(el);
    if (!get(cardCodes, el)) {
      const hiddenInput = tag(el) === 'input' && type(el) === 'hidden';
      const associated = hasLabels || attr(el, 'aria-labelledby') ? labels(el) : '';
      const name = `${el.id} ${attr(el, 'name')}`;
      const label = hiddenInput ? name : `${name} ${attr(el, 'placeholder')} ${attr(el, 'aria-label')} ${attr(el, 'title')} ${associated}`;
      if (test(/(?:^|\s)cc-csc(?:\s|$)/i, attr(el, 'autocomplete')) || test(/cvv|cvc|csc|card[-_\s]?(?:security[-_\s]?)?code/i, label)) {
        put(cardCodes, el, true);
        put(credentials, el, true);
      }
      if (namedCredential(label) || test(cardNumber, label) || (!hiddenInput && codeField(el, label)) || test(creditAuto, attr(el, 'autocomplete'))) {
        put(credentials, el, true);
      }
      // A hidden order number or CSRF token says nothing about what the person typed.
      if (hiddenInput && !get(credentials, el) && !get(marked, el)) return;
      const mask = style(el).webkitTextSecurity;
      const secretLabel = test(/credit[-_\s]?card|card[-_\s]?exp|cc[-_\s]?exp|card[-_\s]?security/i, label);
      if (
        secretLabel ||
        secretHint('name', label) ||
        attr(el, 'data-sensitive') === 'true' ||
        attr(el, 'aria-secret') === 'true' ||
        (mask && mask !== 'none') ||
        test(/(?:^|\D)(?:\d[ -]?){13,19}(?:\D|$)/, raw)
      )
        put(marked, el, true);
    }
    if (get(credentials, el)) {
      credential = true;
      put(marked, el, true);
    }
    if (!get(marked, el)) return;
    const card = get(cardCodes, el);
    const word = card && test(/^\d{3,4}$/, raw);
    // A field filled before sharing may disappear before the first request, without another input event.
    if (word || (!allowed && options?.events && raw)) rememberValue(el, raw, !!word);
    protect(raw, word);
    if (el.isContentEditable) protect(el.textContent);
    if (tag(el) === 'select') {
      for (let i = 0; i < el.options.length; i++) {
        if (!el.options[i].selected) continue;
        protect(el.options[i].value);
        protect(el.options[i].text);
      }
    }
    protect(attr(el, 'value'), card && test(/^\d{3,4}$/, attr(el, 'value')));
    if (tag(el) === 'textarea') protect(el.defaultValue);
    if (raw || attr(el, 'value') || (tag(el) === 'textarea' && el.defaultValue)) {
      populated = true;
      if (get(credentials, el)) heldCredential = true;
    }
  }
  function sensitive(el) {
    for (let node = el; node; node = parent(node)) if (get(marked, node)) return true;
    return false;
  }
  function clean(text) {
    if (!secrets) return text;
    for (let i = 0; i < secrets.length; i++) {
      const { value: secret, word } = secrets[i];
      if (text === secret) return '[REDACTED]';
      if (secret.length < 3 || locate(text, secret) === -1) continue;
      if (word) {
        // Only three or four digits reach this pattern, never a page's expression.
        text = replace(text, new Pattern(`\\b${secret}\\b`, 'g'), '[REDACTED]');
      } else text = join(split(text, secret), '[REDACTED]');
    }
    return text;
  }

  const watchers = new WeakTable();
  const pages = new WeakTable();
  const positions = new WeakTable();
  let nextPage = 0;
  let revision = 0;
  let mutations = 0;
  let changedAt = now();
  function change(state, dom) {
    state.version++;
    revision++;
    changedAt = now();
    if (dom) state.dom++;
  }
  function scroll(state, node) {
    if (node.nodeType === 9) node = node.scrollingElement || node.documentElement;
    if (!node) return;
    const position = `${node.scrollLeft}:${node.scrollTop}`;
    if (get(positions, node) === position) return;
    put(positions, node, position);
    state.scroll++;
    change(state, false);
  }
  function changes(state, batch) {
    if (!batch.length) return;
    mutations += batch.length;
    change(state, true);
    for (let i = 0; i < batch.length; i++) {
      const entry = batch[i];
      if (entry.type === 'attributes') {
        mark(entry.target, entry.attributeName, entry.oldValue);
        mark(entry.target, entry.attributeName, attribute(entry.target, entry.attributeName));
      }
    }
  }
  function watch(root) {
    const doc = root.ownerDocument || root;
    let state = get(pages, doc);
    let observer = get(watchers, root);
    const list = [];
    if (ends && !observer) push(kept, { root, list });
    if (!state) {
      state = { id: `f${++nextPage}`, version: 0, dom: 0, scroll: 0 };
      put(pages, doc, state);
      listen(doc.defaultView, 'resize', () => change(state, false), false, list);
      listen(doc, 'pointerdown', () => state.version++, true, list);
      listen(doc, 'keydown', () => state.version++, true, list);
    }
    if (!observer) {
      if (root !== document) change(state, true);
      observer = MutationObserver ? new MutationObserver((batch) => changes(state, batch)) : {};
      if (observe) observe(observer, root, { subtree: true, attributes: true, attributeOldValue: true, childList: true, characterData: true });
      if (ends && disconnect) push(list, () => disconnect(observer));
      put(watchers, root, observer);
      listen(root, 'load', discover, true, list);
      listen(root, 'focusin', discover, true, list);
      listen(root, 'scroll', (event) => scroll(state, event.target), true, list);
      const edited = (event) => {
        if (event.target?.nodeType === 1 && matches(event.target, fields)) {
          if (matches(event.target, 'input[maxlength="1"]')) splitCodes(root);
          classify(event.target);
          if (sensitive(event.target) && !get(cardCodes, event.target)) rememberValue(event.target, fieldValue(event.target));
        }
        change(state, true);
      };
      listen(root, 'input', edited, true, list);
      listen(root, 'change', edited, true, list);
    }
    if (records) changes(state, records(observer));
    return state;
  }
  function collect() {
    const roots = [document];
    const docs = [];
    let cross = 0;
    for (let i = 0; i < roots.length; i++) {
      const root = roots[i];
      const state = watch(root);
      if (root.nodeType === 9) {
        push(docs, root);
        const view = root.defaultView;
        const size = `${view.innerWidth}:${view.innerHeight}`;
        const position = `${view.scrollX}:${view.scrollY}`;
        if (state.size && state.size !== size) change(state, false);
        if (state.position && state.position !== position) scroll(state, root);
        state.size = size;
        state.position = position;
      }
      const nodes = all(root, '*');
      for (let j = 0; j < nodes.length; j++) {
        const el = nodes[j];
        if (el.shadowRoot) push(roots, el.shadowRoot);
        if (tag(el) === 'iframe' || tag(el) === 'frame') {
          const doc = child(el);
          if (doc?.defaultView) push(roots, doc);
          else cross++;
        }
      }
      splitCodes(root);
      const controls = all(root, fields);
      // Accessing .labels can walk the document for every input, even if it has no labels.
      const hasLabels = controls.length > 0 && all(root, 'label').length > 0;
      for (let j = 0; j < controls.length; j++) classify(controls[j], hasLabels);
    }
    if (ends) {
      const here = [];
      for (let i = 0; i < kept.length; i++) {
        const { root, list } = kept[i];
        if (index(roots, root) >= 0) {
          push(here, kept[i]);
          continue;
        }
        end(list);
        drop(watchers, root);
        // A navigated frame can be a dead wrapper in Firefox. WeakMap.delete needs no property access.
        drop(pages, root);
      }
      kept = here;
    }
    return { roots, docs, cross };
  }
  function observePage(page) {
    const parts = [];
    for (let i = 0; i < page.docs.length; i++) {
      const state = get(pages, page.docs[i]);
      push(parts, `${token}.${state.id}:${state.version}:${state.size}:${state.position}:${state.dom}:${state.scroll}:0`);
    }
    return { revision, observation: join(parts, '|') };
  }
  let render = 0;
  let scheduled = null;
  const cancel = window.cancelAnimationFrame?.bind(window);
  const frame = window.requestAnimationFrame?.bind(window);
  function quiet(page) {
    if (options?.events && scheduled === null && frame) {
      scheduled = frame(() => {
        render++;
        scheduled = null;
      });
    }
    let pendingFonts = 0;
    let pendingImages = 0;
    let loading = false;
    for (let i = 0; i < page.docs.length; i++) {
      const doc = page.docs[i];
      if (doc.readyState !== 'complete') loading = true;
      const fonts = doc.fonts;
      if (fonts && fonts.status === 'loading') {
        const before = pendingFonts;
        if (fontEach)
          fontEach(fonts, (font) => {
            if (font.status === 'loading') pendingFonts++;
          });
        if (before === pendingFonts) pendingFonts++;
      }
    }
    for (let i = 0; i < page.roots.length; i++) {
      const images = all(page.roots[i], 'img');
      for (let j = 0; j < images.length; j++) if (!images[j].complete) pendingImages++;
    }
    const checkpoint = options?.events ? { render, observation: observePage(page).observation } : {};
    return { ...checkpoint, quietMs: max(0, floor(now() - changedAt)), mutations, loading, pendingFonts, pendingImages };
  }

  function hidden(el, semantic = true) {
    const css = style(el);
    return (
      css.display === 'none' ||
      css.visibility === 'hidden' ||
      css.visibility === 'collapse' ||
      css.opacity === '0' ||
      (semantic && (attr(el, 'aria-hidden') === 'true' || attribute(el, 'inert') !== null))
    );
  }
  function visible(el, semantic = true) {
    for (let node = el; node; node = above(node)) if (hidden(node, semantic)) return false;
    return true;
  }
  function textOf(el, includeHidden = false, label = false, limit = 1000001) {
    if (!el || sensitive(el)) return '';
    const stack = [el];
    const parts = [];
    let length = 0;
    while (stack.length && length < limit) {
      const node = pop(stack);
      if (node === null) {
        push(parts, '\n');
        continue;
      }
      if (node.nodeType === 3) {
        const part = cut(clean(node.nodeValue), limit - length);
        push(parts, part);
        length += part.length;
        continue;
      }
      if (node.nodeType !== 1 && node.nodeType !== 11) continue;
      const kind = tag(node);
      if (get(marked, node) || test(/^(script|style|noscript|template|noframes|head|input|textarea)$/, kind)) continue;
      if (label && kind === 'select') continue;
      if (node.nodeType === 1 && !includeHidden && hidden(node, label)) continue;
      if (label && (kind === 'img' || kind === 'area')) push(parts, attr(node, 'alt'));
      if (label && node !== el && attr(node, 'aria-label')) {
        push(parts, attr(node, 'aria-label'));
        continue;
      }
      if (test(/^(address|article|aside|blockquote|br|div|form|h[1-6]|header|footer|li|main|menu|nav|ol|p|pre|section|table|tr|ul|option)$/, kind)) {
        push(parts, '\n');
        push(stack, null);
      } else if (kind === 'td' || kind === 'th') push(parts, '\t');
      let children = (node.shadowRoot || node).childNodes;
      if (kind === 'slot' && assignedNodes) {
        const assigned = assignedNodes(node, { flatten: true });
        if (assigned.length) children = assigned;
      }
      for (let i = children.length - 1; i >= 0; i--) push(stack, children[i]);
    }
    return trim(join(parts, label ? ' ' : ''));
  }
  function labels(el) {
    const parts = [];
    const labelled = compact(attr(el, 'aria-labelledby'));
    if (labelled) {
      const names = split(labelled, ' ');
      for (let i = 0; i < names.length; i++) {
        const source = byId(rootOf(el), names[i]);
        if (source && source !== el) push(parts, attr(source, 'aria-label') || textOf(source, true, true, 640));
      }
      const text = compact(join(parts, ' '), 160);
      if (text) return text;
    }
    const aria = compact(attr(el, 'aria-label'), 160);
    if (aria) return aria;
    const associated = el.labels;
    if (associated) for (let i = 0; i < associated.length; i++) push(parts, textOf(associated[i], false, true, 640));
    else {
      const wrap = closest(el, 'label');
      if (wrap) push(parts, textOf(wrap, false, true, 640));
    }
    return compact(join(parts, ' '), 160);
  }
  function nameOf(el) {
    const label = labels(el);
    if (label) return label;
    const kind = tag(el);
    if (kind === 'input' && !sensitive(el) && test(/^(button|submit|reset)$/, type(el))) return compact(el.value || type(el), 160);
    const content = !test(/^(input|textarea|select)$/, kind) && !el.isContentEditable ? textOf(el, false, true, 640) : '';
    return compact(attr(el, 'alt') || content || attr(el, 'placeholder') || attr(el, 'title') || attr(el, 'aria-description'), 160);
  }
  function roleOf(el) {
    const explicit = lower(compact(attr(el, 'role'), 40));
    if (explicit) return split(explicit, ' ')[0];
    const kind = tag(el);
    if ((kind === 'a' || kind === 'area') && attribute(el, 'href') !== null) return 'link';
    if (kind === 'summary') return 'button';
    if (kind === 'select') return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
    if (kind === 'input') {
      const t = type(el);
      if (test(/^(button|submit|reset|image|file)$/, t)) return 'button';
      if (t === 'checkbox' || t === 'radio') return t;
      if (t === 'range') return 'slider';
      if (t === 'number') return 'spinbutton';
      if (el.list) return 'combobox';
      return t === 'search' ? 'searchbox' : 'textbox';
    }
    if (kind === 'textarea' || el.isContentEditable) return 'textbox';
    return test(/^h[1-6]$/, kind) ? 'heading' : kind;
  }
  function disabled(el) {
    if (el.disabled || matches(el, ':disabled')) return true;
    for (let node = el; node; node = parent(node)) if (attr(node, 'aria-disabled') === 'true' || attribute(node, 'inert') !== null) return true;
    return false;
  }
  const scrollable = (overflow) => test(/auto|scroll|overlay/, overflow);
  function states(el) {
    const out = [];
    const css = style(el);
    const y = scrollable(css.overflowY) && el.scrollHeight > el.clientHeight + 4;
    const x = scrollable(css.overflowX) && el.scrollWidth > el.clientWidth + 4;
    if (x || y) push(out, `scrollable=${y ? 'y' : ''}${x ? 'x' : ''}`);
    if (disabled(el)) push(out, 'disabled');
    if (el.required || attr(el, 'aria-required') === 'true') push(out, 'required');
    if (el.readOnly || attr(el, 'aria-readonly') === 'true') push(out, 'readonly');
    if (rootOf(el).activeElement === el) push(out, 'focused');
    if (el.selected || attr(el, 'aria-selected') === 'true') push(out, 'selected');
    const checked = attr(el, 'aria-checked');
    if (checked === 'mixed' || el.indeterminate) push(out, 'checked=mixed');
    else if (checked || (tag(el) === 'input' && test(/^(checkbox|radio)$/, type(el))))
      push(out, checked ? (checked === 'true' ? 'checked' : 'unchecked') : el.checked ? 'checked' : 'unchecked');
    if (attr(el, 'aria-expanded')) push(out, `expanded=${attr(el, 'aria-expanded')}`);
    if (attr(el, 'aria-pressed')) push(out, `pressed=${attr(el, 'aria-pressed')}`);
    if (tag(el) === 'input' && type(el) === 'file') {
      push(out, 'file-input');
      if (el.accept) push(out, `accept=${compact(el.accept, 120)}`);
    }
    if (el.multiple) push(out, 'multiple');
    return out;
  }
  function offset(frame) {
    const r = box(frame);
    const css = style(frame);
    return { x: r.left + frame.clientLeft + (decimal(css.paddingLeft) || 0), y: r.top + frame.clientTop + (decimal(css.paddingTop) || 0) };
  }
  function geometry(el) {
    const rect = box(el);
    let x = rect.left;
    let y = rect.top;
    let doc = el.ownerDocument;
    let onScreen = true;
    while (doc) {
      const view = doc.defaultView;
      if (x + rect.width <= 0 || y + rect.height <= 0 || x >= view.innerWidth || y >= view.innerHeight) onScreen = false;
      const frame = frameOf(doc);
      if (!frame) break;
      const shift = offset(frame);
      x += shift.x;
      y += shift.y;
      doc = frame.ownerDocument;
    }
    return { x, y, width: rect.width, height: rect.height, onScreen };
  }
  function matcher(query) {
    const form = exec(/^\/(.+)\/([a-z]*)$/, query);
    let pattern;
    if (form) {
      if (form[2] && form[2] !== 'i') bad('Only the i flag is supported');
      try {
        pattern = new Pattern(form[1], form[2]);
      } catch {
        bad('Invalid query pattern');
      }
    }
    const terms = pattern ? [pattern] : split(lower(query), /\s+/);
    const priorities = {
      __proto__: null,
      link: 40,
      button: 35,
      menuitem: 30,
      menuitemcheckbox: 30,
      menuitemradio: 30,
      tab: 25,
      option: 20,
      checkbox: 15,
      radio: 15,
      switch: 15,
      combobox: 10,
      listbox: 10,
      searchbox: 10,
      textbox: 10,
    };
    return (entry) => {
      let href = '';
      if (entry.href) {
        try {
          const url = new URL(entry.href);
          href = url.hostname + decode(url.pathname);
        } catch {
          href = split(entry.href, /[?#]/)[0];
        }
      }
      const values = [entry.name, entry.value || '', entry.role, href];
      const scores = [400, 300, 200, entry.role === 'link' ? 330 : 100];
      let total = 0;
      let best = 0;
      let count = 0;
      for (let i = 0; i < terms.length; i++) {
        let score = 0;
        for (let j = 0; j < values.length; j++) {
          const value = lower(values[j]);
          const at = pattern ? -1 : locate(value, terms[i]);
          if (pattern ? !test(pattern, values[j]) : at < 0) continue;
          score = max(score, scores[j] + (priorities[entry.role] || 0) + (at === 0 ? (value === terms[i] ? 20 : 10) : 0));
          if (score > best) {
            best = score;
            entry.matchField = ['name', 'value', 'role', 'href'][j];
          }
        }
        if (score) count++;
        total += score;
      }
      return total + (count === terms.length ? 1000 : 0);
    };
  }
  const interactive =
    /^(button|link|tab|checkbox|radio|combobox|listbox|menuitem|menuitemcheckbox|menuitemradio|option|searchbox|slider|spinbutton|switch|textbox|treeitem)$/;
  function describe(el, role) {
    const entry = { role, name: nameOf(el), tag: tag(el) };
    if (sensitive(el)) {
      entry.sensitive = true;
      entry.filled = !!fieldValue(el);
    } else if (tag(el) === 'input' || tag(el) === 'textarea' || tag(el) === 'select') {
      const value = fieldValue(el);
      if (type(el) !== 'file' && value) entry.value = compact(value, 120);
    } else if (attr(el, 'aria-valuetext') || attr(el, 'aria-valuenow'))
      entry.value = compact(attr(el, 'aria-valuetext') || attr(el, 'aria-valuenow'), 120);
    if (tag(el) === 'a' && el.href) entry.href = compact(el.href, 240);
    return entry;
  }
  function pageText(docs, hiddenText, budget) {
    const parts = [];
    let remaining = budget;
    for (let i = 0; i < docs.length && remaining > 0; i++) {
      const body = docs[i].body;
      if (!body || tag(body) === 'frameset' || (!hiddenText && !visible(body, false))) continue;
      const part = textOf(body, hiddenText, false, remaining);
      push(parts, part);
      remaining -= part.length;
    }
    return trim(replace(join(parts, '\n'), /\n{3,}/g, '\n\n'));
  }
  function snapshot(request, page) {
    const { mode = 'full' } = request;
    if (!test(/^(full|query|viewport|interactive)$/, string(mode))) bad('Unknown snapshot mode');
    const query = request.query == null ? '' : trim(string(request.query));
    const rank = query && matcher(query);
    const limit = bounded(request.maxElements, 160, 1, 500);
    const chars = bounded(request.textChars, 2400, 0, 30000);
    const headings = [];
    const candidates = [];
    let scanned = 0;
    let scanCapped = false;
    let unfilteredElements = 0;
    const stack = [document.documentElement];
    while (stack.length) {
      const el = pop(stack);
      if (!el) continue;
      if (scanned >= 50000) {
        scanCapped = true;
        break;
      }
      scanned++;
      const kind = tag(el);
      if (test(/^(script|style|noscript|template|head|noframes)$/, kind)) continue;
      if (kind === 'iframe' || kind === 'frame') {
        const doc = child(el);
        if (doc) push(stack, doc.documentElement);
        continue;
      }
      const children = el.children;
      for (let i = children.length - 1; i >= 0; i--) push(stack, children[i]);
      if (el.shadowRoot) {
        const shadow = el.shadowRoot.children;
        for (let i = shadow.length - 1; i >= 0; i--) push(stack, shadow[i]);
      }
      const role = roleOf(el);
      if (role === 'heading' && headings.length < 30 && visible(el)) {
        const name = nameOf(el);
        if (name) push(headings, `heading ${name}`);
      }
      if (!test(interactive, role) && !(el.tabIndex >= 0) && attribute(el, 'onclick') === null && !el.onclick) {
        // A link's icon inherits its cursor, not a second action.
        if (style(el).cursor !== 'pointer' || (parent(el) && style(parent(el)).cursor === 'pointer')) continue;
      }
      if (kind === 'option' || (el.isContentEditable && el.parentElement?.isContentEditable && !attr(el, 'role'))) continue;
      const rect = geometry(el);
      if (rect.width < 1 || rect.height < 1 || !visible(el)) continue;
      unfilteredElements++;
      if (mode === 'viewport' && !rect.onScreen) continue;
      const entry = rank ? describe(el, role) : null;
      const score = rank ? rank(entry) : 0;
      if (rank && !score) continue;
      push(candidates, { el, role, entry, score, inViewport: rect.onScreen, order: scanned });
    }
    sort(candidates, (a, b) => b.score - a.score || b.inViewport - a.inViewport || a.order - b.order);
    const elements = [];
    const selected = [];
    for (let i = 0; i < min(limit, candidates.length); i++) {
      const item = candidates[i];
      const entry = item.entry || describe(item.el, item.role);
      entry.inViewport = item.inViewport;
      entry.states = states(item.el);
      entry.depth = 0;
      for (let p = above(item.el); p; p = above(p)) entry.depth++;
      push(selected, item.el);
      push(elements, entry);
    }
    const raw = mode === 'interactive' ? '' : pageText(page.docs, false, chars * 4 + 1);
    const normalized = compact(clean(raw));
    const text = cut(normalized, chars);
    const snapshotId = `${token}-s${++generation}`;
    refs = create(null);
    current = snapshotId;
    for (let i = 0; i < elements.length; i++) elements[i].ref = remember(selected[i]);
    const warnings = [];
    if (page.cross) push(warnings, 'Cross-origin frames were not read');
    return {
      snapshotId,
      documentId: token,
      ...observePage(page),
      warnings,
      payload: {
        snapshotId,
        url: document.URL,
        title: compact(document.title, 150),
        scrollY: window.scrollY,
        scrollHeight: document.documentElement ? document.documentElement.scrollHeight : window.innerHeight,
        viewportWidth: window.innerWidth,
        viewportHeight: window.innerHeight,
        elements,
        totalElements: candidates.length,
        unfilteredElements,
        scanned,
        scanCapped,
        crossOriginFrames: page.cross,
        headings,
        text,
        textClipped: text.length < normalized.length || raw.length > chars * 4,
        query,
        warnings,
      },
    };
  }
  function mint(snapshotId, selector, limit) {
    check(snapshotId);
    string(selector);
    let nodes;
    try {
      nodes = all(document, selector);
    } catch (error) {
      return { invalid: str(error.message), count: 0, matches: [] };
    }
    const found = [];
    if (nodes.length <= bounded(limit, 50, 0, 50000)) {
      for (let i = 0; i < nodes.length; i++) {
        const el = nodes[i];
        push(found, { ref: remember(el), role: roleOf(el), name: nameOf(el) || el.id });
      }
    }
    return { count: nodes.length, matches: found };
  }

  function frameDocs(page, frame) {
    if (!frame || (!frame.frameId && !frame.sessionId)) return page.docs;
    for (let i = 0; i < page.docs.length; i++) if (!frame.sessionId && get(pages, page.docs[i]).id === frame.frameId) return [page.docs[i]];
    fail('gone', 'Frame unavailable');
  }
  function queryRoots(page, docs, selector, limit) {
    const nodes = [];
    let total = 0;
    for (let i = 0; i < page.roots.length; i++) {
      const root = page.roots[i];
      if (index(docs, root.ownerDocument || root) < 0) continue;
      let list;
      try {
        list = all(root, selector);
      } catch {
        bad('Invalid CSS selector');
      }
      total += list.length;
      for (let j = 0; j < list.length && nodes.length < limit; j++) push(nodes, list[j]);
    }
    return { nodes, total };
  }
  function cells(row) {
    const values = [];
    for (let i = 0; i < row.cells.length; i++) push(values, compact(textOf(row.cells[i]), 200));
    return cut(join(values, ' | '), 400);
  }
  function extract(page, docs, opts) {
    const names = [];
    if (isArray(opts.attributes)) {
      for (let i = 0; i < opts.attributes.length && names.length < 12; i++) if (trim(string(opts.attributes[i]))) push(names, opts.attributes[i]);
    }
    if (!names.length) push(names, 'href', 'src', 'alt', 'title', 'name', 'value');
    const { nodes, total } = queryRoots(page, docs, opts.selector, bounded(opts.limit, 200, 1, 200));
    const rows = [];
    let columns = '';
    for (let i = 0; i < nodes.length; i++) {
      const el = nodes[i];
      const attributes = create(null);
      const secret = sensitive(el);
      for (let j = 0; j < names.length; j++) {
        const key = names[j];
        if (secret && !test(/^(id|title|name|type|aria-label|placeholder|autocomplete)$/i, key)) continue;
        if (test(/^on|^srcdoc$/i, key)) continue;
        const value = key === 'href' && tag(el) === 'a' ? el.href : attr(el, key);
        if (value) attributes[key] = compact(clean(value), 300);
      }
      const table = tag(el) === 'tr' && closest(el, 'table');
      if (table && !columns) {
        const header = table.tHead?.rows[0] || table.rows[0];
        if (header && header !== el && all(header, 'th').length === header.cells.length) columns = cells(header);
      }
      const text = table ? cells(el) : compact(clean(textOf(el, opts.includeHidden === true)), 400);
      push(rows, { text, name: compact(attr(el, 'aria-label') || attr(el, 'title'), 120), attributes });
    }
    return { payload: { url: document.URL, title: document.title, rows, columns, total }, truncated: total > rows.length };
  }
  function read(request, page) {
    const opts = request.options || request;
    const docs = frameDocs(page, opts.frame);
    const kind = request.kind;
    if (kind === 'frames' || kind === 'documents') {
      const entries = [];
      for (let i = 0; i < docs.length; i++) {
        const doc = docs[i];
        const frame = frameOf(doc);
        const info = { frameId: get(pages, doc).id, url: doc.URL };
        if (kind === 'frames') {
          if (frame) {
            info.parentFrameId = get(pages, frame.ownerDocument).id;
            info.name = attr(frame, 'name');
          }
        } else {
          info.origin = doc.location.origin;
          info.title = doc.title;
          info.readyState = doc.readyState;
          info.textLength = pageText([doc], false, 1000001).length;
        }
        push(entries, info);
      }
      return { payload: { [kind]: entries, crossOriginFrames: page.cross }, truncated: false };
    }
    if (kind !== 'text') bad('Unknown read kind');
    if (opts.selector && trim(string(opts.selector))) return extract(page, docs, opts);
    const full = clean(pageText(docs, opts.includeHidden === true, 1000001));
    if (full.length > 1000000) fail('refused', 'Document text exceeded observation limit');
    let offset = bounded(opts.offset, 0, 0, full.length);
    if (offset && code(full, offset) >= 0xdc00 && code(full, offset) <= 0xdfff) offset--;
    const text = cut(slice(full, offset), bounded(opts.maxChars, 8000, 1, 120000));
    return {
      payload: { url: document.URL, title: document.title, text, offset, total: full.length, unfilteredTotal: full.length },
      truncated: offset + text.length < full.length,
    };
  }
  function editability(el) {
    if (!live(el)) return 'stale';
    if (disabled(el)) return 'element is disabled';
    if (el.readOnly || attr(el, 'aria-readonly') === 'true') return 'element is readonly';
    if (!visible(el, false)) return 'element is hidden';
    return '';
  }
  function center(el) {
    if (reveal) reveal(el, { block: 'center', inline: 'center', behavior: 'instant' });
  }
  /** Into view, with the frames that it is in. */
  function bring(el) {
    for (let node = el; node; node = frameOf(node.ownerDocument)) center(node);
  }
  function edited(el, text) {
    const event =
      text != null && InputEvent
        ? new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text })
        : new Event('input', { bubbles: true });
    dispatch(el, event);
    dispatch(el, new Event('change', { bubbles: true }));
    classify(el);
  }
  function fill(el, text) {
    const error = editability(el);
    if (error) return { error };
    const kind = tag(el);
    if (kind !== 'input' && kind !== 'textarea' && !el.isContentEditable) return { error: 'element is not editable' };
    if (type(el) === 'file') return { error: 'file inputs require upload' };
    if (noEditor && kind !== 'input' && kind !== 'textarea')
      return {
        error:
          'this engine has no editor for rich text yet, so nothing was typed; the person cannot type here either. Look for a plain field, or ask them to do this step in another browser',
      };
    center(el);
    focus(el);
    if (text === undefined) return { sensitive: sensitive(el) };
    if (el.isContentEditable) {
      const doc = el.ownerDocument;
      if (!makeRange || !selectContents || !selectionOf || !clearRanges || !addRange) return { error: 'Text selection is unavailable' };
      const range = makeRange(doc);
      selectContents(range, el);
      const selection = selectionOf(doc);
      clearRanges(selection);
      addRange(selection, range);
      return { contentEditable: true, unchanged: true, sensitive: sensitive(el) };
    }
    const setter = kind === 'input' ? inputSetter : areaSetter;
    if (!setter) return { error: 'Input value setter is unavailable' };
    setter(el, text);
    edited(el, text);
    const value = fieldValue(el);
    return sensitive(el) ? { sensitive: true, filled: !!value } : { sensitive: false, value };
  }
  function readOptions(el) {
    if (tag(el) !== 'select') return { custom: true };
    const options = [];
    const size = el.options.length;
    for (let i = 0; i < min(200, size); i++) {
      const item = el.options[i];
      const label = sensitive(el) ? '[REDACTED]' : compact(item.label || item.text || item.value, 200);
      const marks = [];
      if (item.selected) push(marks, 'selected');
      if (disabled(item)) push(marks, 'disabled');
      if (label) push(options, marks.length ? `${label} [${join(marks, ', ')}]` : label);
    }
    return size > 200 ? { options, total: size } : { options };
  }
  function select(el, values) {
    if (!isArray(values)) bad('Expected an array of values');
    const error = editability(el);
    if (error) return { error };
    if (tag(el) !== 'select') return { custom: true, unchanged: true };
    if (el.options.length > 5000) return { error: 'select has too many options' };
    const selected = [];
    for (let i = 0; i < values.length; i++) {
      const wanted = string(values[i]);
      let item;
      for (let j = 0; j < el.options.length; j++) {
        const candidate = el.options[j];
        if (candidate.value !== wanted && (candidate.label || candidate.text) !== wanted) continue;
        if (item) return { error: 'requested option is ambiguous' };
        item = candidate;
      }
      if (!item) return { error: `no option matched the requested value; options include: ${join(take(readOptions(el).options, 0, 8), ' | ')}` };
      if (disabled(item) || item.parentElement.disabled) return { error: 'requested option is disabled' };
      if (index(selected, item) < 0) push(selected, item);
    }
    if (!el.multiple && selected.length !== 1) return { error: 'this select accepts exactly one option' };
    if (el.multiple) {
      for (let i = 0; i < el.options.length; i++) el.options[i].selected = index(selected, el.options[i]) >= 0;
    } else el.selectedIndex = selected[0].index;
    edited(el);
    const actual = [];
    for (let i = 0; i < el.options.length; i++) {
      const item = el.options[i];
      if (item.selected && index(selected, item) !== -1) push(actual, sensitive(el) ? '[REDACTED]' : item.value);
      else if (item.selected) return { error: 'selection changed after input' };
    }
    return actual.length === selected.length ? { values: actual } : { error: 'selection changed after input' };
  }
  function custom(el, wanted) {
    const error = editability(el);
    if (error) return { error };
    const target = closest(el, '[role="combobox"],[role="listbox"],[role="menu"],[aria-haspopup]') || el;
    const ownList = matches(target, '[role="listbox"],[role="menu"],[role="tree"]');
    const names = compact(`${attr(target, 'aria-controls')} ${attr(target, 'aria-owns')}`);
    if (!names && !ownList) return { error: 'control has no associated option list' };
    if (wanted === undefined) {
      if (!ownList && attr(target, 'aria-expanded') !== 'true') {
        center(target);
        click(target);
      }
      return {};
    }
    const roots = ownList ? [target] : [];
    const ids = split(names, ' ');
    for (let i = 0; i < ids.length; i++) {
      const list = byId(rootOf(target), ids[i]);
      if (list && index(roots, list) < 0) push(roots, list);
    }
    let hit;
    let scanned = 0;
    let count = 0;
    const labels = [];
    for (let i = 0; i < roots.length; i++) {
      const items = all(roots[i], '*');
      for (let j = 0; j < items.length; j++) {
        const item = items[j];
        if (++scanned > 5000) return { error: 'associated option list is too large' };
        if (item.shadowRoot) push(roots, item.shadowRoot);
        if (!matches(item, '[role="option"],[role="menuitem"],[role="menuitemcheckbox"],[role="menuitemradio"],[role="treeitem"],[data-value]'))
          continue;
        const r = box(item);
        if (!r.width || !r.height || !visible(item)) continue;
        if (++count > 500) return { error: 'associated option list has too many options' };
        const label = compact(attr(item, 'aria-label') || textOf(item), 2000);
        if (labels.length < 8) push(labels, cut(label, 40));
        if (label !== wanted && compact(attr(item, 'data-value')) !== wanted) continue;
        if (hit && hit !== item) return { error: 'requested option is ambiguous in the associated list' };
        hit = item;
      }
    }
    if (!count) return { pending: true, unchanged: true };
    if (!hit) return { error: `no open option matched exactly; visible options include: ${join(labels, ' | ')}` };
    const reason = editability(hit);
    if (reason) return { error: reason };
    const value = sensitive(el) || sensitive(hit) ? '[REDACTED]' : compact(nameOf(hit) || attr(hit, 'data-value'), 120);
    center(hit);
    click(hit);
    return { values: [value] };
  }
  function hitAt(doc, x, y) {
    let hit = hitDoc?.(doc, x, y);
    for (let i = 0; i < 32 && hit && hit.shadowRoot && hitShadow; i++) {
      const inner = hitShadow(hit.shadowRoot, x, y);
      if (!inner || inner === hit) break;
      hit = inner;
    }
    return hit;
  }
  /** The page stays where it is as long as the element can be pressed there. */
  function point(el) {
    const found = pointNow(el);
    if (found.error !== 'covered') return found;
    bring(el);
    return pointNow(el);
  }
  function pointNow(el) {
    if (disabled(el)) return { error: 'disabled' };
    const candidates = [el];
    if (el.labels) for (let i = 0; i < el.labels.length; i++) push(candidates, el.labels[i]);
    const points = [
      [0.5, 0.5],
      [0.25, 0.25],
      [0.75, 0.25],
      [0.25, 0.75],
      [0.75, 0.75],
    ];
    const controls = 'a[href],button,input,select,textarea,summary,[role="button"],[role="link"]';
    const control = closest(el, controls);
    let blocker;
    let rendered = false;
    for (let i = 0; i < candidates.length; i++) {
      const candidate = candidates[i];
      const r = box(candidate);
      if (!r.width || !r.height || !visible(candidate, false)) continue;
      rendered = true;
      for (let j = 0; j < points.length; j++) {
        let x = r.left + r.width * points[j][0];
        let y = r.top + r.height * points[j][1];
        let doc = el.ownerDocument;
        const hit = hitAt(doc, x, y);
        if (!hit) continue;
        const hitControl = closest(hit, controls);
        const label = closest(hit, 'label');
        const related =
          hit === el ||
          hit === candidate ||
          (contains(candidate, hit) && !hitControl) ||
          (control && control === hitControl) ||
          (label && label.control === el) ||
          (tag(control) === 'a' && tag(hitControl) === 'a' && control.href === hitControl.href);
        if (!related) {
          blocker = hit;
          continue;
        }
        while (doc !== document) {
          const frame = frameOf(doc);
          for (let node = frame; node; node = parent(node)) {
            const transform = style(node).transform;
            if (transform && transform !== 'none') return { error: 'transformed-frame' };
          }
          const shift = offset(frame);
          x += shift.x;
          y += shift.y;
          doc = frame.ownerDocument;
          if (hitAt(doc, x, y) !== frame) return { error: 'covered', covering: 'parent frame overlay' };
        }
        return { x, y, via: i ? 'label' : 'control' };
      }
    }
    if (!rendered) return { error: 'not-visible' };
    if (!blocker) return { error: 'covered', covering: 'another element' };
    const escapeCss = (s) => replace(s, /[^A-Za-z0-9_-]/g, '\\$&');
    let selector = blocker.id ? `#${escapeCss(blocker.id)}` : tag(blocker);
    if (!blocker.id && blocker.classList)
      for (let i = 0; i < min(2, blocker.classList.length); i++) selector += `.${escapeCss(blocker.classList[i])}`;
    return { error: 'covered', covering: `${tag(blocker)} "${cut(nameOf(blocker), 60)}"`, coveringSelector: selector };
  }
  function scrollBy(el, dx = 0, dy) {
    const doc = el ? el.ownerDocument : document;
    let node = el;
    while (node) {
      const css = style(node);
      if (
        (dx && scrollable(css.overflowX) && node.scrollWidth > node.clientWidth) ||
        (dy !== 0 && scrollable(css.overflowY) && node.scrollHeight > node.clientHeight)
      )
        break;
      node = parent(node);
    }
    node = node || doc.scrollingElement || doc.documentElement;
    const x = node.scrollLeft;
    const y = node.scrollTop;
    const top = dy == null ? round((el ? node.clientHeight : window.innerHeight) * 0.8) : dy;
    if (!finite(dx) || !finite(top)) bad('Invalid scroll distance');
    if (move) move(node, { left: dx, top, behavior: 'instant' });
    else {
      node.scrollLeft += dx;
      node.scrollTop += top;
    }
    const changed = node.scrollLeft !== x || node.scrollTop !== y;
    if (changed) scroll(get(pages, doc), node);
    return el
      ? { changed, scrollLeft: round(node.scrollLeft), scrollTop: round(node.scrollTop) }
      : { scrollY: round(window.scrollY), scrollHeight: round(node.scrollHeight), viewportHeight: round(window.innerHeight) };
  }
  const scrollTargets = new WeakTable();
  let scrollToken = 0;
  function scrollText(page, frame, wanted, apply) {
    const docs = frameDocs(page, frame);
    const key = docs[0];
    if (apply != null) {
      const last = get(scrollTargets, key);
      put(scrollTargets, key, null);
      if (!last || last.token !== apply || !live(last.el)) return { scrolled: false };
      center(last.el);
      return { scrolled: true };
    }
    const id = `${token}:${++scrollToken}`;
    put(scrollTargets, key, null);
    const phrase = lower(string(wanted));
    if (!phrase) bad('Missing phrase');
    for (let i = 0; i < page.roots.length; i++) {
      const root = page.roots[i];
      const doc = root.ownerDocument || root;
      if (index(docs, doc) < 0) continue;
      const walker = makeWalker(doc, root, 4);
      for (let node = nextNode(walker); node; node = nextNode(walker)) {
        const el = node.parentElement || root.host;
        if (!el || test(/^(script|style|noscript|template|title|textarea)$/, tag(el)) || sensitive(el)) continue;
        const line = compact(clean(node.nodeValue));
        const at = locate(lower(line), phrase);
        if (at < 0 || !visible(el, false) || !box(el).width || !box(el).height) continue;
        put(scrollTargets, key, { token: id, el });
        const start = max(0, at - 40);
        const end = start + max(120, phrase.length + 40);
        return { token: id, found: true, text: (start ? '…' : '') + slice(line, start, end) + (end < line.length ? '…' : '') };
      }
    }
    return { token: id, found: false };
  }

  // Keep the label patterns and processor list in step with assets/page/approval-rules.json.
  const commitControlLabel = new Pattern(
    '\\b(?:place\\s+(?:your\\s+|my\\s+)?order\\b|submit\\s+(?:your\\s+|my\\s+)?(?:order|payment)\\b(?!\\s+(?!(?:now|for|and|' +
      'of)\\b)[a-z])|complete\\s+(?:your\\s+|my\\s+)?(?:order|purchase|payment)\\b(?!\\s+(?!(?:now|for|and|of)\\b)[a-z])|' +
      'confirm\\s+(?:(?:your\\s+|my\\s+)?(?:order|payment|purchase)\\b(?!\\s+(?!(?:now|for|and|of)\\b)[a-z])|(?:and|' +
      '&)\\s+pay\\b)|subscribe\\s+(?:and|&)\\s+pay\\b|check\\s*out\\s+(?:and|&)\\s+pay\\b|pay\\s+(?:and|&)\\s+(?:confirm|' +
      'complete|submit|order|place)\\b|(?:authori[sz]e|make|send)\\s+(?:your\\s+|my\\s+)?payment\\b(?!\\s+(?!(?:now|for|' +
      'and|of)\\b)[a-z])|pay\\s+(?:now\\b|(?:(?:[a-z]{1,2}\\s*)?[$€£¥₩₹]|(?:aed|afn|amd|ang|aoa|ars|aud|awg|azn|bam|bbd|' +
      'bdt|bgn|bhd|bif|bmd|bnd|bob|brl|bsd|btn|bwp|byn|bzd|cad|cdf|chf|clp|cny|cop|crc|cup|cve|czk|djf|dkk|dop|dzd|' +
      'egp|ern|etb|eur|fjd|fkp|gbp|gel|ghs|gip|gmd|gnf|gtq|gyd|hkd|hnl|htg|huf|idr|ils|inr|iqd|irr|isk|jmd|jod|jpy|' +
      'kes|kgs|khr|kmf|kpw|krw|kwd|kyd|kzt|lak|lbp|lkr|lrd|lsl|lyd|mad|mdl|mga|mkd|mmk|mnt|mop|mru|mur|mvr|mwk|mxn|' +
      'myr|mzn|nad|ngn|nio|nok|npr|nzd|omr|pab|pen|pgk|php|pkr|pln|pyg|qar|ron|rsd|rub|rwf|sar|sbd|scr|sdg|sek|sgd|' +
      'shp|sle|sos|srd|ssp|stn|syp|szl|thb|tjs|tmt|tnd|ttd|twd|tzs|uah|ugx|usd|uyu|uzs|ves|vnd|vuv|wst|xaf|xcd|xof|' +
      'xpf|yer|zar|zmw|zwg)\\b)\\s*\\d|(?:all|top|try)\\s+\\d[\\d,]*\\.\\d{2}\\b|\\d[\\d.,]*\\b(?!\\s+(?!now\\b)[a-z])|' +
      '\\d[\\d.,]*\\s*(?:[$€£¥₩₹원]|(?:aed|afn|all|amd|ang|aoa|ars|aud|awg|azn|bam|bbd|bdt|bgn|bhd|bif|bmd|bnd|bob|brl|' +
      'bsd|btn|bwp|byn|bzd|cad|cdf|chf|clp|cny|cop|crc|cup|cve|czk|djf|dkk|dop|dzd|egp|ern|etb|eur|fjd|fkp|gbp|gel|' +
      'ghs|gip|gmd|gnf|gtq|gyd|hkd|hnl|htg|huf|idr|ils|inr|iqd|irr|isk|jmd|jod|jpy|kes|kgs|khr|kmf|kpw|krw|kwd|kyd|' +
      'kzt|lak|lbp|lkr|lrd|lsl|lyd|mad|mdl|mga|mkd|mmk|mnt|mop|mru|mur|mvr|mwk|mxn|myr|mzn|nad|ngn|nio|nok|npr|nzd|' +
      'omr|pab|pen|pgk|php|pkr|pln|pyg|qar|ron|rsd|rub|rwf|sar|sbd|scr|sdg|sek|sgd|shp|sle|sos|srd|ssp|stn|syp|szl|' +
      'thb|tjs|tmt|tnd|top|try|ttd|twd|tzs|uah|ugx|usd|uyu|uzs|ves|vnd|vuv|wst|xaf|xcd|xof|xpf|yer|zar|zmw|zwg)\\b)))|' +
      '결제\\s*하기|주문\\s*하기|주문\\s*확정|(?:바로|지금)\\s*결제|(?:\\d[\\d.,]*\\s*(?:원|[$€£¥₩₹])|[$€£¥₩₹]\\s*\\d[\\d.,]*)\\s*결제|' +
      'zahlungspflichtig\\s+bestellen|kostenpflichtig\\s+bestellen|jetzt\\s+bezahlen|realizar\\s+(?:el\\s+)?pedido|' +
      'confirmar\\s+(?:el\\s+|la\\s+)?(?:pedido|pago|compra)|pagar\\s+ahora|pagar\\s+agora|payer\\s+maintenant|' +
      'confirmer\\s+(?:la\\s+|ma\\s+)?commande|注文を確定|購入を確定|提交订单|提交訂單|立即支付|立即付款|确认支付|' +
      '確認支付',
    'i'
  );
  const cardPagePayLabel = new Pattern(
    '^(?:pay(?:\\s+(?:with|by|for|order|invoice|total|balance|bill)\\b.*)?|purchase|donate(?:\\s+now)?|결제)$|' +
      '\\b(?:pay\\s+with\\s+(?:card|credit|debit)|donate\\s+(?:now\\b|(?:(?:[a-z]{1,2}\\s*)?[$€£¥₩₹]|(?:usd|eur|gbp|jpy|' +
      'krw|cad|aud|chf|cny|inr|hkd|sgd|nzd)\\b)\\s*\\d|\\d[\\d,]*\\.\\d{2}\\b|\\d[\\d.,]*\\s*(?:[$€£¥₩₹원]|(?:usd|eur|gbp|jpy|' +
      'krw|cad|aud|chf|cny|inr|hkd|sgd|nzd)\\b)))',
    'i'
  );
  const checkoutEntryLabel = new Pattern(
    '^(?:(?:proceed|go|continue)\\s+to\\s+)?check\\s*out\\b|^(?:buy(?:\\s+it)?\\s+now|add\\s+to\\s+(?:cart|bag)|' +
      'view\\s+(?:cart|bag)|cart)\\b|장바구니|주문서\\s*(?:작성|이동)|결제하러\\s*가기',
    'i'
  );
  const processors = [
    'js.stripe.com',
    'checkout.stripe.com',
    'js.braintreegateway.com',
    'assets.braintreegateway.com',
    'checkoutshopper-live.adyen.com',
    'checkoutshopper-live-us.adyen.com',
    'checkoutshopper-live-au.adyen.com',
    'checkoutshopper-live-apse.adyen.com',
    'checkoutshopper-live-in.adyen.com',
    'checkoutshopper-test.adyen.com',
    'www.paypal.com',
    'www.sandbox.paypal.com',
  ];

  function targetOf(page, doc, spec) {
    if (!spec) return {};
    if (spec.selector) {
      const { nodes, total } = queryRoots(page, [doc], string(spec.selector), spec.nth || 1);
      return { el: spec.nth || total === 1 ? nodes[(spec.nth || 1) - 1] : null };
    }
    const point = spec.point;
    if (!point && !spec.useActive) return {};
    let x = point?.x;
    let y = point?.y;
    for (;;) {
      let el = point ? hitAt(doc, x, y) : doc.activeElement;
      if (!point) while (el?.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
      if (tag(el) !== 'iframe' && tag(el) !== 'frame') return { el };
      doc = child(el);
      if (!doc) return { inIframe: true };
      if (point) {
        const shift = offset(el);
        x -= shift.x;
        y -= shift.y;
      }
    }
  }
  function controlOf(el) {
    for (let node = el; node; node = parent(node)) {
      if (test(interactive, roleOf(node)) || matches(node, 'button,select,input,textarea,summary,a[href]')) return node;
    }
    return el;
  }
  function owner(el) {
    return 'form' in el ? el.form : closest(el, 'form');
  }
  function submitter(el, form) {
    return !!form && test(/^(input|button)$/, tag(el)) && test(/^(submit|image)$/, type(el));
  }
  function defaultButton(form) {
    if (!form) return null;
    const items = all(rootOf(form), 'button,input');
    for (let i = 0; i < items.length; i++) {
      const node = items[i];
      if (node.form === form && submitter(node, form) && !disabled(node)) return node;
    }
    return null;
  }
  function cardEvidence(page, hosts) {
    const { nodes } = queryRoots(page, page.docs, 'input,select,iframe', Infinity);
    for (let i = 0; i < nodes.length; i++) {
      const el = nodes[i];
      if (!visible(el) || !box(el).width || !box(el).height) continue;
      if (tag(el) === 'iframe') {
        if (el.src && index(hosts, lower(new URL(el.src, document.baseURI).hostname)) !== -1) return true;
      } else if (
        test(/(?:^|\s)cc-(number|exp|exp-month|exp-year|csc|name)(?:\s|$)/i, attr(el, 'autocomplete')) ||
        test(/(cardnum|ccnum|cardexp|ccexp|cvc|cvv)/, replace(lower(el.name + el.id), /[^a-z0-9]/g, ''))
      )
        return true;
    }
    return false;
  }
  function payment(page, doc, ref, mode, hosts = processors) {
    const pageCardEvidence = cardEvidence(page, hosts);
    const resolved = [];
    const answer = { pageCardEvidence, resolved, payment: false };
    if (mode === '__page_card__') return answer;
    const spec = mode?.selector ? mode : mode && finite(mode.x) ? { point: mode } : { useActive: true };
    const target = ref ? { el: ref } : targetOf(page, doc, spec);
    if (target.inIframe) answer.inIframe = true;
    if (!target.el) return answer;
    const el = controlOf(target.el);
    const implicit = mode === null || mode === true || mode === '__this_submit__' || mode?.implicitSubmit;
    const role = attr(el, 'role');
    const navigates = tag(el) === 'a' && !role && !!attr(el, 'href') && !test(/^(#|javascript:)/i, trim(attr(el, 'href')));
    let button = el;
    if (tag(el) === 'input' && !test(/^(submit|button|image|reset)$/, type(el))) button = implicit ? defaultButton(owner(el)) : null;
    else if (role === 'tab' || role === 'option' || type(el) === 'reset' || el.isContentEditable || test(/^(select|textarea)$/, tag(el)))
      button = null;
    else if (!test(/^(button|input|a)$/, tag(el)) && !test(/^(button|menuitem|menuitemradio|menuitemcheckbox)$/, role) && !el.onclick) button = null;
    const text = button ? lower(nameOf(button)) : '';
    const result = exec(commitControlLabel, text);
    const commitLabel = !!result && (!navigates || result.index === 0);
    const payLabel = commitLabel || (!navigates && !test(checkoutEntryLabel, text) && test(cardPagePayLabel, text));
    push(resolved, { index: 0, commitLabel, payLabel });
    answer.payment = commitLabel || (payLabel && pageCardEvidence);
    return answer;
  }
  function deleteMethod(el, submitting) {
    if (disabled(el) || !test(/^_?method$/i, attr(el, 'name'))) return false;
    if (!submitting && (tag(el) === 'button' || test(/^(submit|reset|button|image)$/, type(el)))) return false;
    if (test(/^(radio|checkbox)$/, type(el)) && !el.checked) return false;
    return lower(compact(el.value)) === 'delete';
  }
  function deletes(el, base, prefix) {
    if (!el) return false;
    if (lower(attr(el, `${prefix}method`)) === 'delete') return true;
    const action = attr(el, `${prefix}action`);
    if (!action) return false;
    try {
      return lower(param(new URL(action, base).searchParams, '_method') || '') === 'delete';
    } catch {
      return false;
    }
  }
  function receiver(action, doc) {
    if (!action) return doc.URL;
    try {
      const url = new URL(action, doc.baseURI);
      if (test(/^https?:$/, url.protocol)) return url.href;
    } catch {}
    return 'opaque:';
  }
  function sensitivity(el) {
    const secret = sensitive(el);
    const known =
      tag(el) === 'select' ||
      tag(el) === 'textarea' ||
      el.isContentEditable ||
      test(/^(textbox|searchbox|combobox|checkbox|radio|switch)$/, roleOf(el)) ||
      (tag(el) === 'input' && test(/^(text|search|email|url|tel|number|date|time|datetime-local|month|week|color|range|checkbox|radio)$/, type(el)));
    return { sensitive: secret, nonSecret: !secret && !!known };
  }
  const searchName = /^(?:q|query|search|keyword|검색|検索|搜索|搜尋|Suche|buscar|rechercher|cerca|pesquisar|поиск|tìm kiếm)$/i;
  function plainSearch(container, button, candidates) {
    if (!test(/^(?:get)?$/i, attr(container, 'method')) || (button && !test(/^(?:get)?$/i, attr(button, 'formmethod')))) return false;
    let search = !!closest(container, 'search,[role="search"]');
    let text;
    let count = 0;
    for (let i = 0; i < candidates.length; i++) {
      const node = candidates[i];
      if (tag(node) === 'textarea') return false;
      if (tag(node) === 'input' && type(node) === 'hidden') continue;
      if (tag(node) === 'input' && test(/^(password|file)$/, type(node))) return false;
      if (roleOf(node) === 'searchbox' || (tag(node) === 'input' && type(node) === 'search')) search = true;
      if (roleOf(node) === 'textbox' || (tag(node) === 'input' && type(node) === 'text')) {
        count++;
        text = node;
      }
    }
    return search || (count === 1 && (test(searchName, attr(text, 'name')) || test(searchName, nameOf(text))));
  }
  function inspect(raw) {
    if (!raw || !live(raw)) return null;
    const el = controlOf(raw);
    const doc = el.ownerDocument;
    const form = owner(el);
    const submit = submitter(el, form);
    const button = submit ? el : defaultButton(form);
    const action = attr(el, 'formaction') || (button && attr(button, 'formaction')) || (form && attr(form, 'action'));
    const role = test(/^(html|body)$/, tag(el)) ? 'document' : roleOf(el);
    const label = role === 'document' ? '' : nameOf(el) || compact(attr(el, 'name'), 80);
    const href = trim(attr(el, 'href'));
    const link = role === 'link' && tag(el) === 'a' && !el.onclick && !!href && href[0] !== '#' && receiver(href, doc) !== 'opaque:';
    const result = {
      resolved: true,
      inIframe: false,
      elementKey: identity(raw),
      label,
      text: label,
      role,
      ...sensitivity(el),
      isSubmitControl: submit,
      isSearchForm: false,
      isButtonLike: submit || test(/^(button|menuitem|menuitemcheckbox|menuitemradio|tab|switch|option)$/, role) || (tag(el) === 'a' && !link),
      isNavigatingLink: link,
      hasCredentialField: !!get(credentials, el),
      receiverUrl: receiver(action, doc),
      isDeleteForm:
        deleteMethod(el, submit) ||
        !!(button && deleteMethod(button, true)) ||
        deletes(form, doc.baseURI, '') ||
        deletes(button, doc.baseURI, 'form'),
    };
    const rect = geometry(el);
    const x = max(0, round(rect.x));
    const y = max(0, round(rect.y));
    const width = min(innerWidth, round(rect.x + rect.width)) - x;
    const height = min(innerHeight, round(rect.y + rect.height)) - y;
    if (width > 0 && height > 0 && rect.onScreen) {
      result.rect = { x, y, width, height };
      result.viewport = { width: innerWidth, height: innerHeight };
    }
    const container = form || closest(el, '[role="form"],search,[role="search"]');
    if (!container) return result;
    const controls = all(container, fields);
    const candidates = form?.elements ? take(form.elements, 0) : [];
    for (let i = 0; i < controls.length; i++) if (index(candidates, controls[i]) < 0) push(candidates, controls[i]);
    // Enter uses the default button, which can override the method on the form.
    const sends = button || (!form && (closest(el, 'button,input[type=submit]') || all(container, 'button,input[type=submit]')[0]));
    if (form || matches(container, 'search,[role="search"]')) result.isSearchForm = plainSearch(container, sends, candidates);
    const formFields = [];
    for (let i = 0; i < candidates.length; i++) {
      const node = candidates[i];
      if (deleteMethod(node, false)) result.isDeleteForm = true;
      if (node === el || disabled(node) || !visible(node) || !matches(node, fields)) continue;
      if (get(credentials, node)) result.hasCredentialField = true;
      if (formFields.length >= 24 || test(/^(hidden|submit|button|reset|image|file)$/, type(node))) continue;
      const flags = sensitivity(node);
      const masked = !flags.nonSecret;
      let value = fieldValue(node);
      if (tag(node) === 'select') {
        const chosen = [];
        for (let j = 0; j < node.options.length; j++) if (node.options[j].selected) push(chosen, node.options[j].text);
        value = join(chosen, ', ');
      }
      if (type(node) === 'checkbox' || type(node) === 'radio') {
        if (!node.checked) continue;
        value = type(node) === 'checkbox' ? 'checked' : labels(node) || value;
      }
      if (value) push(formFields, { ...flags, masked, label: nameOf(node) || attr(node, 'name'), value: masked ? '••••' : compact(value, 120) });
    }
    if (formFields.length) result.formFields = formFields;
    return result;
  }
  function inspectPage(page, doc, specs) {
    if (specs === '__scan_sensitive__') {
      const { nodes } = queryRoots(page, page.docs, fields, Infinity);
      let hasPopulatedSensitive = false;
      for (let i = 0; i < nodes.length; i++) {
        if (visible(nodes[i], false) && box(nodes[i]).width && fieldValue(nodes[i]) && !sensitivity(nodes[i]).nonSecret) {
          hasPopulatedSensitive = true;
          break;
        }
      }
      return { hasPopulatedSensitive, unreadableFrames: page.cross };
    }
    if (!isArray(specs)) bad('Expected inspection targets');
    const out = [];
    for (let i = 0; i < specs.length; i++) {
      const target = targetOf(page, doc, specs[i]);
      push(out, target.inIframe ? { resolved: false, inIframe: true } : inspect(target.el));
    }
    return out;
  }

  const aliases = {
    red: ['red', '빨강', '빨간'],
    orange: ['orange', '주황'],
    yellow: ['yellow', '노랑', '노란'],
    green: ['green', '초록', '녹색'],
    blue: ['blue', '파랑', '파란'],
    purple: ['purple', '보라'],
    pink: ['pink', '분홍'],
    black: ['black', '검정', '검은'],
    white: ['white', '흰색', '하얀'],
    gray: ['gray', 'grey', '회색'],
    top: ['top', '위', '상단'],
    bottom: ['bottom', '아래', '하단'],
    left: ['left', '왼쪽'],
    right: ['right', '오른쪽'],
    center: ['center', 'middle', '중앙', '가운데'],
  };
  const colors = {
    red: [220, 45, 45],
    orange: [235, 130, 25],
    yellow: [235, 210, 35],
    green: [45, 165, 70],
    blue: [45, 105, 220],
    purple: [135, 70, 190],
    pink: [225, 90, 155],
    black: [25, 25, 25],
    white: [245, 245, 245],
    gray: [135, 135, 135],
  };
  function canonical(token) {
    const names = keys(aliases);
    for (let i = 0; i < names.length; i++) {
      const words = aliases[names[i]];
      for (let j = 0; j < words.length; j++) if (locate(token, words[j]) !== -1) return names[i];
    }
    return token;
  }
  function colorOf(css) {
    const rgb = exec(/rgba?\((\d+)[, ]+(\d+)[, ]+(\d+)/i, css);
    if (!rgb) return '';
    let distance = Infinity;
    let best = '';
    const names = keys(colors);
    for (let i = 0; i < names.length; i++) {
      const target = colors[names[i]];
      const next = (rgb[1] - target[0]) ** 2 + (rgb[2] - target[1]) ** 2 + (rgb[3] - target[2]) ** 2;
      if (next < distance) {
        distance = next;
        best = names[i];
      }
    }
    return best;
  }
  function visual(page, raw = '', maximum) {
    const query = lower(trim(string(raw)));
    const words = split(query, /[^\p{L}\p{N}_-]+/u);
    const terms = [];
    for (let i = 0; i < words.length; i++) {
      const word = canonical(words[i]);
      if (word && !test(/^(find|locate|show|click|button|element|찾아|찾기|버튼|요소|줘|주세요)$/, word) && index(terms, word) < 0) push(terms, word);
    }
    const candidates = [];
    const { nodes } = queryRoots(page, page.docs, '*', 50000);
    for (let i = 0; i < nodes.length && candidates.length < 2000; i++) {
      const el = nodes[i];
      const kind = tag(el);
      const role = lower(attr(el, 'role') || kind);
      const css = style(el);
      if (
        !test(/^(a|button|input|select|textarea|summary|canvas|svg|img)$/, kind) &&
        !test(interactive, role) &&
        !el.onclick &&
        css.cursor !== 'pointer'
      )
        continue;
      const rect = geometry(el);
      if (!rect.onScreen || rect.width < 2 || rect.height < 2 || !visible(el, false)) continue;
      const x = round(rect.x + rect.width / 2);
      const y = round(rect.y + rect.height / 2);
      const horizontal = x < innerWidth / 3 ? 'left' : x > (innerWidth * 2) / 3 ? 'right' : 'center';
      const vertical = y < innerHeight / 3 ? 'top' : y > (innerHeight * 2) / 3 ? 'bottom' : 'center';
      const position = vertical === 'center' && horizontal === 'center' ? 'center' : `${vertical}-${horizontal}`;
      const background = colorOf(css.backgroundColor);
      const color = background && background !== 'white' && css.backgroundColor !== 'rgba(0, 0, 0, 0)' ? background : colorOf(css.color);
      const name = nameOf(el);
      const haystack = `${kind} ${role} ${lower(name)} ${color} ${position}`;
      let score = query && locate(haystack, query) !== -1 ? 120 : 5;
      for (let j = 0; j < terms.length; j++)
        if (locate(haystack, terms[j]) !== -1) score += test(/^(top|bottom|left|right|center)$/, terms[j]) ? 18 : 25;
      if (!query || score > 5)
        push(candidates, { score, tag: kind, role, name, color, position, x, y, width: round(rect.width), height: round(rect.height) });
    }
    sort(candidates, (a, b) => b.score - a.score || a.width * a.height - b.width * b.height);
    return { candidates: take(candidates, 0, bounded(maximum, 10, 1, 50)), total: candidates.length };
  }
  function call(el, name, args, page) {
    switch (name) {
      case 'connected':
        return true;
      case 'connected-key':
        return { connected: true, key: get(identities, el) || '' };
      case 'node-identity':
        return get(identities, el) || '';
      case 'element-probe':
        return { fileInput: tag(el) === 'input' && type(el) === 'file' };
      case 'editability':
        return editability(el);
      case 'fill-ref':
        return fill(el, string(args[0]));
      case 'focus-ref':
        return fill(el);
      case 'read-editor-text':
        return sensitive(el) ? '' : textOf(el);
      case 'read-checked':
        return tag(el) === 'input' && test(/^(checkbox|radio)$/, type(el))
          ? { checked: !!el.checked, radio: type(el) === 'radio' }
          : { error: 'element is not a checkbox or radio button' };
      case 'read-select-options':
        return readOptions(el);
      case 'select-native':
        return select(el, args[0]);
      case 'open-custom':
        return custom(el);
      case 'pick-custom':
        return custom(el, string(args[0]));
      case 'scroll-within-ref':
        return scrollBy(el, args[0], args[1]);
      case 'ref-rect': {
        bring(el);
        const { x, y, width, height } = geometry(el);
        return width && height && visible(el, false) ? { x, y, width, height } : { error: 'not-visible' };
      }
      case 'ref-point-probe':
        return point(el);
      case 'approval-inspect':
        return inspect(el);
      case 'payment-evidence':
        return payment(page, el.ownerDocument, el, args[0], args[1]);
      default:
        bad('Unknown ref function');
    }
  }
  function run(request, page, args) {
    const doc = frameDocs(page, request.frame)[0];
    switch (request.name) {
      case 'visual-locator':
        return visual(page, args[0], args[1]);
      case 'scroll-page':
        return scrollBy(null, args[0], args[1]);
      case 'scroll-text':
        return scrollText(page, request.frame, args[0], args[1]);
      case 'scroll-text-match':
        return scrollText(page, request.frame, args[0]);
      case 'scroll-text-apply':
        return scrollText(page, request.frame, null, args[0]);
      case 'page-geometry':
        return { url: doc.URL, width: round(doc.defaultView.innerWidth), height: round(doc.defaultView.innerHeight) };
      case 'selector-query':
        return { table: true, ...mint(args[0], args[1], args[2]) };
      case 'approval-inspect':
        return inspectPage(page, doc, args[0]);
      case 'payment-evidence':
        return payment(page, doc, null, args.length ? args[0] : '__page_card__', args[1]);
      default:
        bad('Unknown page function');
    }
  }
  // Compile only the opt-in request, outside the closure that owns the refs.
  let evaluateRef;
  // biome-ignore lint/security/noGlobalEval: Only the host can opt an agent tab into model scripts.
  const evaluatePage = allowed && window.eval;
  // The promise that the last script came to. Requests are answered at once, so the host comes back for its value.
  const pending = {};
  let scripts = 0;
  let waited;
  function settle(value) {
    if (value === null || typeof value !== 'object') return value;
    const script = { id: scripts + 1, done: false, threw: false, value: undefined };
    const ends = (threw) => (result) => {
      script.done = true;
      script.threw = threw;
      script.value = result;
    };
    try {
      then(value, ends(false), ends(true));
    } catch {
      return value;
    }
    scripts = script.id;
    waited = script;
    return pending;
  }
  function settled(id) {
    if (!waited || waited.id !== id) fail('gone', 'The page went on before the script ended');
    if (!waited.done) return pending;
    const { threw, value } = waited;
    waited = undefined;
    if (threw) throw value;
    return value;
  }
  function masks(page) {
    const rects = [];
    for (let i = 0; i < page.roots.length; i++) {
      const nodes = all(page.roots[i], `${fields},iframe,frame`);
      for (let j = 0; j < nodes.length; j++) {
        const el = nodes[j];
        const frame = tag(el) === 'iframe' || tag(el) === 'frame';
        if (frame) {
          if (!options?.web || child(el)?.defaultView) continue;
        } else {
          const value = fieldValue(el);
          if (!value || (!sensitive(el) && !remembered(value))) continue;
        }
        const rect = geometry(el);
        if (rect.width && rect.height && rect.onScreen) push(rects, { ...rect, kind: frame ? 'frame' : 'field', key: identity(el) });
        if (rects.length > 256) fail('refused', 'Too many fields to cover');
      }
    }
    return { rects };
  }
  function requestValue(request, page) {
    const args = request.args == null ? [] : request.args;
    if (!isArray(args)) bad('Expected positional arguments');
    switch (request.do) {
      case 'snapshot':
        return snapshot(request, page);
      case 'revision':
        return observePage(page);
      case 'masks':
        return masks(page);
      case 'quiet':
        return quiet(page);
      case 'read':
        return read(request, page);
      case 'mint':
        return mint(request.snapshotId, request.selector, request.limit);
      case 'call':
        check(request.snapshotId);
        return call(resolve(request.ref), request.name, args, page);
      case 'run':
        return run(request, page, args);
      case 'evaluate': {
        if (!allowed) fail('refused', 'Evaluation is disabled');
        checkEvaluation();
        const text = string(request.text);
        if (request.snapshotId != null) check(request.snapshotId);
        if (request.ref == null) return settle(evaluatePage(text));
        const el = resolve(request.ref);
        if (sensitive(el)) fail('refused', 'Sensitive field');
        if (!evaluateRef) evaluateRef = Compile('element', 'script', 'return eval(script);');
        return settle(invoke(evaluateRef, el, [el, text]));
      }
      case 'settled':
        if (!allowed) fail('refused', 'Evaluation is disabled');
        checkEvaluation(true);
        return settled(request.id);
      default:
        bad('Unknown request');
    }
  }
  // Only stringify primitives. A page may have installed toJSON even on Object.prototype.
  function encode(value, bounded) {
    sort(secrets, (a, b) => b.value.length - a.value.length);
    const path = [];
    let left = bounded ? 998000 : Infinity;
    function quote(raw, protocol = false) {
      const text = protocol ? raw : clean(raw);
      if (!bounded) return stringify(text);
      let bytes = 2;
      for (let i = 0; i < text.length; i++) {
        const c = code(text, i);
        bytes += c < 32 || (c >= 0xd800 && c <= 0xdfff) ? 6 : c === 34 || c === 92 ? 2 : c < 128 ? 1 : c < 2048 ? 2 : 3;
        if (bytes + 6 > left) {
          left = 0;
          return stringify(`${cut(text, i)}…`);
        }
      }
      left -= bytes;
      return stringify(text);
    }
    function visit(item, depth, protocol = false) {
      if (typeof item === 'string') return quote(item, protocol);
      if (typeof item === 'function') return quote(`[Function ${item.name || 'anonymous'}]`);
      if (typeof item === 'bigint' || typeof item === 'symbol') return quote(str(item));
      if (item == null || typeof item !== 'object') {
        const literal = stringify(item) || 'null';
        if (bounded && typeof item === 'number' && remembered(literal)) return quote('[REDACTED]');
        left -= literal.length;
        return literal;
      }
      if (depth >= 64) return quote('[Depth limit]');
      if (index(path, item) >= 0) return quote('[Circular]');
      push(path, item);
      const array = isArray(item);
      const names = array ? null : keys(item);
      const count = array ? item.length : names.length;
      left -= 2;
      const parts = [];
      for (let i = 0; i < count; i++) {
        if (left < 96) {
          push(parts, array ? '"[Truncated]"' : '"…":"[Truncated]"');
          left = 0;
          break;
        }
        const key = array ? i : names[i];
        const descriptor = getOwnPropertyDescriptor(item, key);
        if (!array && (!descriptor || (own(descriptor, 'value') && descriptor.value === undefined))) continue;
        left -= 2;
        const prefix = array ? '' : `${quote(key, !bounded)}:`;
        if (left < 64) {
          push(parts, `${prefix}null`);
          break;
        }
        const child = descriptor && own(descriptor, 'value') ? descriptor.value : descriptor ? '[Accessor]' : null;
        // A three-digit code can occur in a timestamp. Do not rewrite opaque handles or wire names.
        const handle =
          !bounded &&
          !array &&
          prototypeOf(item) !== null &&
          test(/^(ref|snapshotId|documentId|observation|elementKey|key|frameId|parentFrameId|token|no)$/, key);
        push(parts, prefix + visit(child, depth + 1, handle));
      }
      pop(path);
      return array ? `[${join(parts, ',')}]` : `{${join(parts, ',')}}`;
    }
    return visit(value, 0);
  }
  function errorText(error) {
    if (error && error.failure === failure) return encode({ no: error.no, why: error.why }, false);
    const why = str(error);
    const location = exec(/<anonymous>:(\d+):(\d+)/, str(error?.stack));
    const line = error?.lineNumber || (location && +location[1]);
    const column = error?.columnNumber || (location && +location[2]);
    const result = { no: 'threw', why };
    if (isInteger(line)) result.line = line;
    if (isInteger(column)) result.column = column;
    return encode(result, true);
  }
  // An open root may appear between host polls. Start tracking it before the next input.
  function discover(event) {
    const node = event.target;
    if (node?.nodeType !== 1) return;
    if (node.shadowRoot) watch(node.shadowRoot);
    if (tag(node) === 'iframe' || tag(node) === 'frame') {
      const doc = child(node);
      if (doc?.defaultView) watch(doc);
    }
  }
  // Keep only bounded primitive messages. Redact them against the fields found on the next request.
  let events = [];
  if (options?.events) {
    const log = (kind, text) => {
      if (!disposed && events.length < 32 && typeof text === 'string') push(events, { kind, text: cut(text, 1024) });
    };
    listen(window, 'error', (event) => log('exception', event.message));
    listen(window, 'unhandledrejection', (event) => log('exception', typeof event.reason === 'string' ? event.reason : 'Unhandled rejection'));
    if (options.nativeConsole) agent.log = (kind, text) => log(kind === 'warn' ? 'warning' : kind, text);
    const console = options.nativeConsole ? null : window.console;
    for (const kind of ['log', 'info', 'debug', 'warn', 'error']) {
      const original = console?.[kind];
      if (typeof original !== 'function') continue;
      try {
        const wrapper = (...args) => {
          if (disposed) return invoke(original, console, args);
          const words = [];
          for (let i = 0; i < min(10, args.length); i++) {
            const item = args[i];
            push(words, typeof item === 'string' ? cut(item, 1024) : item == null || typeof item !== 'object' ? str(item) : '[object]');
          }
          log(kind === 'warn' ? 'warning' : kind, join(words, ' '));
          return invoke(original, console, args);
        };
        console[kind] = wrapper;
        if (!allowed) push(cleanup, () => {
          if (console[kind] === wrapper) console[kind] = original;
        });
      } catch {
        // A page may have frozen its console.
      }
    }
  }
  function dispose() {
    if (disposed) return;
    disposed = true;
    current = '';
    refs = create(null);
    recent = [];
    events = [];
    if (scheduled !== null) cancel?.(scheduled);
    for (let i = 0; i < kept.length; i++) end(kept[i].list);
    kept = [];
    end(cleanup);
  }
  try {
    collect();
  } catch (error) {
    dispose();
    throw error;
  }
  function agent(text) {
    if (disposed) return '{"no":"gone","why":"Sharing ended"}';
    try {
      secrets = take(recent);
      credential = false;
      populated = false;
      let request;
      try {
        request = parse(string(text));
      } catch {
        bad('Invalid JSON');
      }
      if (!request || typeof request !== 'object' || isArray(request) || !own(request, 'do')) bad('Expected a request');
      const page = collect();
      sort(secrets, (a, b) => b.value.length - a.value.length);
      const value = requestValue(request, page);
      const evaluating = request.do === 'evaluate' || request.do === 'settled';
      if (evaluating || request.do === 'call') collect();
      if (evaluating) checkEvaluation(true);
      if (value === pending) return `{"pending":${waited.id}}`;
      const result = encode(value, evaluating);
      if (!events.length) return `{"ok":${result}}`;
      const messages = encode(events, false);
      events = [];
      return `{"ok":${result},"events":${messages}}`;
    } catch (error) {
      try {
        collect();
        return errorText(error);
      } catch {
        return '{"no":"threw","why":"Page exception"}';
      }
    } finally {
      secrets = undefined;
    }
  }
  if (!allowed && options?.events) agent.dispose = dispose;
  return agent;
} /* biome-ignore format: The host can append the call directly. */)
