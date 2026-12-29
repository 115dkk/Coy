import { NetUtil } from 'resource://gre/modules/NetUtil.sys.mjs';

const iconLimit = 512 * 1024;

// Let Gecko apply the document's image policy, mixed content checks and cookie rules, including on redirects.
function iconChannel(doc, link, url) {
  const node = link ?? doc;
  const principal = doc.nodePrincipal;
  const load = Ci.nsILoadInfo;
  let flags = link?.crossOrigin == null ? load.SEC_ALLOW_CROSS_ORIGIN_INHERITS_SEC_CONTEXT : load.SEC_REQUIRE_CORS_INHERITS_SEC_CONTEXT;
  if (link?.crossOrigin === 'use-credentials') flags |= load.SEC_COOKIES_INCLUDE;
  const channel = Services.io.newChannelFromURI(Services.io.newURI(url), node, principal, principal,
    flags | load.SEC_DISALLOW_SCRIPT, Ci.nsIContentPolicy.TYPE_INTERNAL_IMAGE_FAVICON);
  channel.loadGroup = doc.documentLoadGroup;
  channel.loadFlags |= Ci.nsIRequest.LOAD_BACKGROUND;
  if (channel instanceof Ci.nsIHttpChannel) {
    const referrer = Cc['@mozilla.org/referrer-info;1'].createInstance(Ci.nsIReferrerInfo);
    if (link) referrer.initWithElement(link);
    else referrer.initWithDocument(doc);
    channel.referrerInfo = referrer;
    channel.QueryInterface(Ci.nsIHttpChannelInternal).blockAuthPrompt = true;
  }
  return channel;
}

function readIcon(channel) {
  return new Promise((resolve, reject) => {
    let bytes = 0;
    const parts = [];
    channel.asyncOpen({
      onStartRequest(request) {
        request.QueryInterface(Ci.nsIChannel);
        if (request.contentLength > iconLimit || (request instanceof Ci.nsIHttpChannel && !request.requestSucceeded)) {
          request.cancel(Cr.NS_BINDING_ABORTED);
        }
      },
      onDataAvailable(request, stream, offset, count) {
        bytes += count;
        if (bytes > iconLimit) return request.cancel(Cr.NS_BINDING_ABORTED);
        parts.push(NetUtil.readInputStream(stream, count));
      },
      onStopRequest(request, status) {
        if (!Components.isSuccessCode(status) || !bytes || bytes > iconLimit) return reject();
        resolve(new Blob(parts, { type: request.QueryInterface(Ci.nsIChannel).contentType }));
      },
    });
  });
}

async function drawIcon(win, blob) {
  if (blob.type === 'image/svg+xml') {
    // ImageBitmap cannot decode SVG in this ESR. Only load it as an image, never as a scriptable document.
    const reader = new FileReader();
    const src = await new Promise((resolve, reject) => {
      reader.onload = () => resolve(reader.result);
      reader.onerror = reject;
      reader.readAsDataURL(blob);
    });
    // Decode the bytes outside the page. Its image policy was checked on the original channel, not on our synthetic data: URL.
    const tools = Cc['@mozilla.org/image/tools;1'].getService(Ci.imgITools);
    const uri = Services.io.newURI(src);
    const principal = Services.scriptSecurityManager.createNullPrincipal({});
    const channel = Services.io.newChannelFromURI(uri, null, principal, principal,
      Ci.nsILoadInfo.SEC_ALLOW_CROSS_ORIGIN_INHERITS_SEC_CONTEXT | Ci.nsILoadInfo.SEC_DISALLOW_SCRIPT, Ci.nsIContentPolicy.TYPE_IMAGE);
    // The channel finishes before an SVG has its size. Wait for both notifications.
    const loaded = Promise.withResolvers();
    const observer = tools.createScriptedObserver({ loadComplete: loaded.resolve });
    const decoded = await new Promise((resolve, reject) => {
      tools.decodeImageFromChannelAsync(uri, channel, (image, status) => image ? resolve(image) : reject(status), observer);
    });
    await loaded.promise;
    const ratio = Math.min(1, 32 / decoded.width, 32 / decoded.height);
    const stream = tools.encodeScaledImage(decoded, 'image/png',
      Math.max(1, Math.round(decoded.width * ratio)), Math.max(1, Math.round(decoded.height * ratio)));
    return 'data:image/png;base64,' + btoa(NetUtil.readInputStreamToString(stream, stream.available()));
  }
  const image = await win.createImageBitmap(blob);
  try {
    const canvas = win.document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
    const ratio = Math.min(1, 32 / image.width, 32 / image.height);
    canvas.width = Math.max(1, Math.round(image.width * ratio));
    canvas.height = Math.max(1, Math.round(image.height * ratio));
    canvas.getContext('2d').drawImage(image, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL('image/png');
  } finally {
    image.close?.();
  }
}

// A child lives for one document. Never give its scripts access to chrome, the
// control connection or the paths returned by the desktop's file picker.
export class CoyPageChild extends JSWindowActorChild {
  actorCreated() {
    const { installPolicy } = ChromeUtils.importESModule('resource://coy/actors/CoyPageParent.sys.mjs');
    installPolicy();
  }

  get top() { return !this.browsingContext.parent; }

  handleEvent(event) {
    const win = this.contentWindow;
    const target = event.composedTarget ?? event.target;
    switch (event.type) {
      case 'DOMDocElementInserted':
        if (this.top) {
          const utils = win.windowUtils;
          utils.loadSheetUsingURIString('data:text/css,:root%7Bscrollbar-width%3Anone!important%7D', utils.USER_SHEET);
        }
        return;
      case 'pageshow': case 'DOMContentLoaded':
        if (this.top) this.icon();
        return this.extent();
      case 'pagehide':
        this.dispose();
        this.iconRequest?.cancel(Cr.NS_BINDING_ABORTED);
        this.iconRequest = null;
        this.lastIcon = null;
        return this.sendAsyncMessage('dismiss');
      case 'DOMLinkAdded': case 'DOMLinkChanged':
        if (this.top) this.icon();
        return;
      case 'MozAfterPaint': {
        // A frame of another site tells of its own: the page around it hears nothing of that.
        if (event.boundingClientRect.width > 0) this.sendAsyncMessage('damage');
        return this.extent();
      }
      case 'scroll': case 'resize': return this.extent();
      case 'mousemove': {
        if (target.nodeType !== 1) return;
        const kind = win.getComputedStyle(target).cursor.split(',').at(-1).trim();
        if (kind !== this.cursor) this.sendAsyncMessage('cursor', { kind });
        this.cursor = kind;
        return;
      }
    }
    if (event.defaultPrevented || !target.closest) return;
    const href = target.closest('a[href],area[href]')?.href;
    const link = typeof href === 'string' ? href : null;
    const select = target.closest('select');
    if (event.type === 'contextmenu') {
      event.preventDefault();
      this.menu(event, target, link);
    } else if (event.type === 'auxclick' && event.button === 1 && link) {
      event.preventDefault();
      this.sendAsyncMessage('opens', { url: link });
    } else if (event.type === 'click' && link && !/^(https?:|javascript:|#)/i.test(link)) {
      event.preventDefault();
      if (this.top) this.sendAsyncMessage('leads', { url: link });
    } else if (select && !select.matches(':disabled') &&
               ((event.type === 'mousedown' && event.button === 0) || (event.type === 'keydown' && [' ', 'F4'].includes(event.key)))) {
      event.preventDefault();
      select.focus();
      this.choose(select);
    }
  }

  async icon() {
    const doc = this.document;
    if (!/^https?:/.test(doc.URL)) return;
    const link = doc.querySelector('link[rel~="icon" i]');
    const url = link?.href || `${doc.location.origin}/favicon.ico`;
    if (typeof url !== 'string' || url === this.lastIcon) return;
    this.iconRequest?.cancel(Cr.NS_BINDING_ABORTED);
    this.iconRequest = null;
    this.lastIcon = null;
    if (!/^(?:https?:|data:image\/)/i.test(url) || url.length > (url.startsWith('data:') ? 2 * iconLimit : 65536) || !URL.canParse(url)) return;
    this.lastIcon = url;
    let channel;
    try {
      channel = iconChannel(doc, link, url);
      this.iconRequest = channel;
      const blob = await readIcon(channel);
      if (this.iconRequest !== channel) return;
      const png = await drawIcon(this.contentWindow, blob);
      if (this.iconRequest === channel) this.sendAsyncMessage('icon', png);
    } catch {
      // No icon is better than a broken one. The document might also have gone away.
    } finally {
      if (this.iconRequest === channel) this.iconRequest = null;
    }
  }

  listenToConsole() {
    const storage = Cc['@mozilla.org/consoleAPI-storage;1'].getService(Ci.nsIConsoleAPIStorage);
    const id = this.manager.innerWindowId;
    const listener = event => {
      const message = event.wrappedJSObject;
      if (message.innerID !== id || !['log', 'info', 'debug', 'warn', 'error'].includes(message.level)) return;
      // Only primitives cross into the content sandbox. Never invoke a page object's string conversion here.
      const words = [];
      for (const item of message.arguments.slice(0, 10)) {
        words.push(item !== null && ['object', 'function'].includes(typeof item) ? '[object]' : String(item).slice(0, 1024));
      }
      this.agent?.log(message.level, words.join(' '));
    };
    storage.addLogEventListener(listener, Services.scriptSecurityManager.getSystemPrincipal());
    this.stopListening = () => storage.removeLogEventListener(listener);
  }

  dispose() {
    if (!this.sandbox) return;
    this.stopListening?.();
    this.stopListening = null;
    try { this.agent?.dispose?.(); } finally {
      Cu.nukeSandbox(this.sandbox);
      this.sandbox = this.agent = null;
    }
  }

  didDestroy() { this.dispose(); }

  receiveMessage({ name, data }) {
    if (name === 'unshare') return this.dispose();
    if ((name === 'ask' || name === 'share') && this.top) {
      if (data.origin && (this.document.nodePrincipal.originNoSuffix !== data.origin || !/^https?:/.test(this.document.documentURI))) {
        this.dispose();
        return null;
      }
      if (name === 'share') this.dispose();
      if (!this.agent) {
        // The sandbox runs with the window's principal. Gecko reports console calls without a page-visible wrapper.
        const win = this.contentWindow;
        if (this.document.nodePrincipal.isSystemPrincipal) throw new Error('Not a content document');
        const sandbox = Cu.Sandbox(win, { sandboxPrototype: win, wantXrays: false, wantComponents: false });
        const make = Services.scriptloader.loadSubScriptWithOptions('resource://coy/actors/page-agent.js', {
          target: sandbox, wantReturnValue: true,
        });
        this.sandbox = sandbox;
        const options = Cu.cloneInto({ evaluate: !data.origin, events: true, nativeConsole: true, web: data.web }, sandbox);
        // Xrays hide the log and dispose properties of the sandbox's own function.
        this.agent = Cu.waiveXrays(make(options));
        this.listenToConsole();
      }
      return name === 'share' ? true : this.agent(data.text);
    }
    if (name === 'focused') return this.document.hasFocus();
    // Whoever hears the answer knows that the keys before the question were handled.
    if (name === 'typed') return;
    if (name === 'gesture') return this.document.hasValidTransientUserGestureActivation && this.document.hasFocus();
    if (name !== 'scrollTo' || !this.top) return;
    const win = this.contentWindow;
    win.scrollTo({ left: win.scrollMinX + data.x, top: win.scrollMinY + data.y, behavior: 'instant' });
    this.extent(true);
  }

  extent(force = false) {
    if (!this.top) return;
    const win = this.contentWindow;
    // Extent and scrollTo both count the page's own CSS pixels, not the chrome window's.
    const viewWidth = win.innerWidth;
    const viewHeight = win.innerHeight;
    const extent = {
      x: win.scrollX - win.scrollMinX, y: win.scrollY - win.scrollMinY,
      width: win.scrollMaxX - win.scrollMinX + viewWidth, height: win.scrollMaxY - win.scrollMinY + viewHeight,
      viewWidth, viewHeight, fullZoom: this.browsingContext.fullZoom,
    };
    const key = JSON.stringify(extent);
    if (force || key !== this.lastExtent) this.sendAsyncMessage('extent', extent);
    this.lastExtent = key;
  }

  menu(event, target, link) {
    const writes = target.isContentEditable || target.matches('textarea:read-write,input:read-write');
    const edits = ['selectAll'];
    if (!target.matches('input[type=password]') && (this.contentWindow.getSelection().toString() || target.selectionStart < target.selectionEnd)) {
      edits.push('copy');
      if (writes) edits.push('cut');
    }
    const picture = target.closest('img')?.currentSrc;
    // Unlike getElementBoundingScreenRect, screenX and screenY are in the document's pixels.
    const ratio = this.contentWindow.devicePixelRatio;
    this.sendQuery('menu', {
      x: event.screenX * ratio, y: event.screenY * ratio, link: link?.length <= 65536 ? link : null,
      picture: picture?.length <= 65536 ? picture : null, writes, edits,
    }).catch(() => {}); // The page may already be gone.
  }

  async choose(select) {
    const win = this.contentWindow;
    const { x, y, width, height } = win.windowUtils.getElementBoundingScreenRect(select);
    const rows = [];
    const options = [];
    let budget = 900 * 1024;
    const encoder = new TextEncoder();
    for (const node of select.querySelectorAll('option,optgroup')) {
      const heading = node.localName === 'optgroup';
      const row = {
        label: node.label.slice(0, 300).toWellFormed(), heading, within: node.parentElement.localName === 'optgroup',
        disabled: node.matches(':disabled'), chosen: !!node.selected,
      };
      budget -= encoder.encode(JSON.stringify(row)).length + 1;
      if (budget < 0 || rows.length === 10000) break;
      rows.push(row);
      if (!heading) options.push(node);
    }
    const chosen = await this.sendQuery('choice', { x, y, width, height, multiple: select.multiple, rows }).catch(() => null);
    if (!select.isConnected || !chosen) return;
    const indices = new Set(chosen);
    let changed = false;
    options.forEach((option, index) => {
      if (option.closest('select') !== select || option.matches(':disabled') || (!select.multiple && !indices.has(index))) return;
      if (option.selected === indices.has(index)) return;
      option.selected = indices.has(index);
      changed = true;
    });
    if (changed) {
      for (const name of ['input', 'change']) select.dispatchEvent(new win.Event(name, { bubbles: true }));
    }
  }
}
