import { installPolicy } from 'resource://coy/actors/CoyPageParent.sys.mjs';
import { picture, print, write } from 'resource://coy/modules/Output.sys.mjs';

const origin = 'http://document.coy';

export class Layout {
  pages = new Map();
  keys = new Map();

  constructor(win, send) {
    this.win = win;
    this.send = send;
    Services.prefs.getDefaultBranch('').setBoolPref('print.enabled', true);
    installPolicy();
    ChromeUtils.registerWindowActor('CoyLayout', {
      child: { esModuleURI: 'resource://coy/actors/CoyLayoutChild.sys.mjs', events: { DOMDocElementInserted: { capture: true } } },
      matches: [`${origin}/*`, 'about:blank'],
    });
    Services.obs.addObserver(this, 'http-on-modify-request');
    Services.obs.addObserver(this, 'http-on-examine-response');
  }

  observe(channel, topic) {
    channel.QueryInterface(Ci.nsIHttpChannel);
    if (topic === 'http-on-examine-response') {
      if (channel.responseStatus !== 200) channel.cancel(Cr.NS_BINDING_ABORTED);
      return;
    }
    const key = this.keys.get(channel.loadInfo.originAttributes.userContextId);
    if (!key || channel.URI.prePath !== origin || channel.loadInfo.externalContentPolicyType === Ci.nsIContentPolicy.TYPE_WEBSOCKET) {
      channel.cancel(Cr.NS_BINDING_ABORTED);
      return;
    }
    channel.setRequestHeader('X-Coy-Document', key, false);
  }

  handle(message) {
    const reply = error => this.send({ type: 'layout', id: message.id, error });
    this.run(message).then(() => reply(), error => {
      console.error(error);
      reply(String(error).slice(0, 1000));
    });
  }

  async run(message) {
    const { type, target, container } = message;
    if (type === 'create') {
      this.keys.set(container, message.key);
      const page = new Document(this.win, container);
      this.pages.set(target, page);
      return page.open();
    }
    if (type === 'dispose') {
      this.keys.delete(container);
      for (const [id, page] of this.pages) {
        if (page.container === container) this.remove(id);
      }
      const failed = await new Promise(resolve => Services.clearData.deleteDataFromOriginAttributesPattern({ userContextId: container }, resolve));
      if (failed & Ci.nsIClearDataService.CLEAR_COOKIES_AND_SITE_DATA) throw new Error('Could not clear document storage');
      return;
    }
    if (type === 'close') return this.remove(target);
    return this.pages.get(target).handle(message);
  }

  remove(target) {
    this.pages.get(target)?.win.close();
    this.pages.delete(target);
  }

  close() {
    Services.obs.removeObserver(this, 'http-on-modify-request');
    Services.obs.removeObserver(this, 'http-on-examine-response');
    for (const target of this.pages.keys()) this.remove(target);
  }
}

class Document {
  media = '';
  scale = 1;
  width = 800;
  height = 600;

  constructor(parent, container) {
    this.container = container;
    this.win = Services.ww.openWindow(parent, 'chrome://coy/content/page.xhtml', '_blank', 'chrome,dialog=no,resizable', null);
  }

  get context() { return this.browser.browsingContext; }
  get actor() { return this.context.currentWindowGlobal.getActor('CoyLayout'); }

  async open() {
    await new Promise(resolve => this.win.addEventListener('load', resolve, { once: true }));
    const empty = this.win.document.getElementById('page');
    // The load context is fixed when the browser joins the document.
    const browser = this.browser = empty.cloneNode(false);
    browser.setAttribute('usercontextid', this.container);
    browser.setAttribute('transparent', 'true');
    empty.replaceWith(browser);
    browser.docShellIsActive = true;
    browser.addEventListener('DOMWindowClose', event => event.preventDefault());
    this.win.browserDOMWindow = new PrintWindow(this);
    this.resize();
    await this.navigate('about:blank');
  }

  resize() {
    const { width, height, scale } = this;
    if (!(Number.isInteger(width) && width > 0 && width <= 16384 && Number.isInteger(height) && height > 0 && height <= 16384 && scale > 0 && scale <= 8)) {
      throw new Error('Invalid layout viewport');
    }
    this.win.resizeTo(width, height);
    this.browser.style.cssText = `flex:none;width:${width}px;height:${height}px;min-width:${width}px;min-height:${height}px`;
    this.context.overrideDPPX = scale;
  }

  async prepare() {
    this.context.overrideDPPX = this.scale;
    this.context.mediumOverride = this.media;
    await this.actor.sendQuery('prepare');
  }

  async navigate(url) {
    if (url !== 'about:blank' && !url.startsWith(`${origin}/`)) throw new Error('Not a document address');
    const { browser, win } = this;
    await new Promise((resolve, reject) => {
      const stop = error => {
        win.clearTimeout(timer);
        browser.removeProgressListener(listener);
        if (error) reject(error);
        else resolve();
      };
      const timer = win.setTimeout(() => stop(new Error('Document load timed out')), 28000);
      const listener = {
        QueryInterface: ChromeUtils.generateQI(['nsIWebProgressListener', 'nsISupportsWeakReference']),
        onStateChange(progress, request, flags, status) {
          const { STATE_STOP, STATE_IS_NETWORK } = Ci.nsIWebProgressListener;
          if (!progress.isTopLevel || !(flags & STATE_STOP) || !(flags & STATE_IS_NETWORK)) return;
          if (!Components.isSuccessCode(status)) stop(new Error(`Document load failed: ${status}`));
          else if (browser.currentURI.spec === url) stop();
        },
      };
      browser.addProgressListener(listener);
      browser.loadURI(Services.io.newURI(url), { triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() });
    });
    await this.prepare();
  }

  async handle({ type, params, url, input, output, clip, transparent, write: replaces }) {
    switch (type) {
      case 'Page.navigate': return this.navigate(url);
      case 'Emulation.setDeviceMetricsOverride':
        this.width = params.width;
        this.height = params.height;
        this.scale = params.deviceScaleFactor;
        this.resize();
        return this.prepare();
      case 'Emulation.setEmulatedMedia':
        this.media = params.media;
        return this.prepare();
      case 'Runtime.evaluate': {
        const expression = await IOUtils.readUTF8(input);
        const answer = await this.actor.sendQuery('evaluate', { expression, write: replaces });
        if (replaces) await this.prepare();
        return write(output, new TextEncoder().encode(answer));
      }
      case 'Page.captureScreenshot': return picture(this, output, clip, transparent);
      case 'Page.printToPDF': {
        if (params.preferCSSPageSize) return print(this.context, output, params);
        const actor = this.actor;
        await actor.sendQuery('paper', true);
        try {
          await print(this.context, output, params);
        } finally {
          await actor.sendQuery('paper', false);
        }
        return;
      }
      default: throw new Error('Unknown layout command');
    }
  }
}

// Printing asks the embedding application for a home for a static clone, not a new tab.
class PrintWindow {
  constructor(page) { this.page = page; }
  QueryInterface = ChromeUtils.generateQI(['nsIBrowserDOMWindow']);
  get tabCount() { return 1; }
  canClose() { return true; }
  createContentWindow(...args) { return this.openURI(...args); }
  createContentWindowInFrame(...args) { return this.openURIInFrame(...args); }
  openURIInFrame(uri, params, where) { return this.clone(params.openWindowInfo, where); }
  openURI(uri, info, where) { return this.clone(info, where)?.browsingContext ?? null; }

  clone(info, where) {
    if (where !== Ci.nsIBrowserDOMWindow.OPEN_PRINT_BROWSER || !info || info.isForWindowDotPrint) return null;
    const doc = this.page.win.document;
    const browser = doc.createXULElement('browser');
    browser.openWindowInfo = info;
    browser.setAttribute('type', 'content');
    browser.setAttribute('remote', 'true');
    browser.setAttribute('remoteType', this.page.context.currentRemoteType);
    browser.style.visibility = 'collapse';
    browser.addEventListener('DOMWindowClose', event => {
      event.stopPropagation();
      event.preventDefault();
      browser.remove();
    });
    doc.documentElement.append(browser);
    return browser;
  }
}
