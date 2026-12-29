import { Askers } from 'resource://coy/modules/Askers.sys.mjs';
import { Frames } from 'resource://coy/modules/Frames.sys.mjs';
import { Input } from 'resource://coy/modules/Input.sys.mjs';
import { installQuestions, Questions } from 'resource://coy/modules/Questions.sys.mjs';
import { installPolicy, register } from 'resource://coy/actors/CoyPageParent.sys.mjs';

const progress = Ci.nsIWebProgressListener;
const byBrowser = new WeakMap();
const lookup = browser => byBrowser.get(browser);
const allowed = url => /^https?:\/\//i.test(url) || url === 'about:blank';

// Setting SANDBOXED_DOWNLOADS on the browsing context itself would also
// disallow a page with Cross-Origin-Opener-Policy, including Google's home.
function attachment(channel) {
  try {
    return channel.contentDisposition === Ci.nsIChannel.DISPOSITION_ATTACHMENT;
  } catch {
    return false;
  }
}

export class Pages {
  pages = new Map();

  constructor(win, send) {
    this.win = win;
    this.askers = new Askers(win);
    this.send = send;
    installQuestions(lookup);
    register(lookup);
    installPolicy();
    Services.obs.addObserver(this, 'http-on-modify-request');
    Services.obs.addObserver(this, 'http-on-examine-response');
  }

  // Progress notifications can skip a redirect. Observe the requests themselves,
  // and only those for a top level document, never its frames or subresources.
  observe(channel, topic) {
    channel.QueryInterface(Ci.nsIHttpChannel);
    if (channel.loadInfo.externalContentPolicyType !== Ci.nsIContentPolicy.TYPE_DOCUMENT) return;
    const context = channel.loadInfo.targetBrowsingContext;
    const page = lookup(context?.embedderElement);
    if (!page) return;
    if (topic === 'http-on-modify-request') {
      page.leads(channel.URI.spec);
    } else if (attachment(channel)) {
      channel.cancel(Cr.NS_BINDING_ABORTED);
    } else if (channel.responseStatus === 403) {
      let why;
      try { why = channel.getResponseHeader('Coy-Why'); } catch { return; }
      if (!['home', 'name', 'refused', 'silent', 'noWay'].includes(why)) return;
      channel.cancel(Cr.NS_BINDING_ABORTED);
      // The proxy can be quicker than stop. A page opened elsewhere must not replace this one with about:blank.
      let elsewhere = false;
      try { elsewhere = channel.getResponseHeader('Coy-Elsewhere') === '1'; } catch {}
      if (elsewhere) {
        // Unless the page has gone on to another address by now.
        page.halted ||= channel.URI.spec === page.wanted;
        return;
      }
      page.missing(channel.URI, why);
    }
  }

  handle(message) {
    const id = message.page;
    const page = this.pages.get(id);
    if (message.type === 'open') {
      this.pages.set(id, new Page(this, message));
    } else if (message.type === 'close') {
      this.pages.delete(id);
      this.askers.forget(id);
      page?.close();
      this.send({ type: 'closed', page: id });
    } else {
      page?.handle(message);
    }
  }

  fail(id, error) {
    console.error(error);
    const page = this.pages.get(id);
    if (page) page.fail();
    else this.send({ type: 'failed', page: id, why: 'Gecko could not handle the page.' });
  }

  close() {
    Services.obs.removeObserver(this, 'http-on-modify-request');
    Services.obs.removeObserver(this, 'http-on-examine-response');
    for (const page of this.pages.values()) page.close();
    this.pages.clear();
    this.askers.clear();
  }
}

// Remote progress requests expose the URI but not nsIRequest.status or
// nsIChannel.securityInfo. The stop notification carries the original nsresult.
function why(status) {
  const nss = Cc['@mozilla.org/nss_errors_service;1'].getService(Ci.nsINSSErrorsService);
  try {
    const code = nss.getErrorName(status);
    if (code.includes('EXPIRED')) return 'expired';
    if (code.includes('NOT_YET_VALID')) return 'notYetValid';
    if (code.includes('BAD_CERT_DOMAIN')) return 'otherName';
    if (/UNKNOWN_ISSUER|SELF_SIGNED/.test(code)) return 'unknownIssuer';
    return nss.getErrorClass(status) === nss.ERROR_CLASS_BAD_CERT ? 'certificate' : 'unencrypted';
  } catch {
    // Not an NSS error.
  }
  switch (status) {
    case Cr.NS_ERROR_UNKNOWN_HOST: return 'name';
    case Cr.NS_ERROR_CONNECTION_REFUSED: return 'refused';
    case Cr.NS_ERROR_NET_TIMEOUT: return 'silent';
    case Cr.NS_ERROR_OFFLINE:
    case Cr.NS_ERROR_NET_INTERRUPT: return 'noWay';
    case Cr.NS_ERROR_PROXY_FORBIDDEN:
    case Cr.NS_ERROR_UNKNOWN_PROXY_HOST:
    case Cr.NS_ERROR_PROXY_CONNECTION_REFUSED: return 'proxy';
    case Cr.NS_ERROR_NET_RESET: return 'broken';
    case Cr.NS_ERROR_REDIRECT_LOOP: return 'redirects';
    default: return 'other';
  }
}

function address(value) {
  if (typeof value !== 'string' || value.length > 65536) return null;
  const parsed = URL.parse(value);
  return parsed && new TextEncoder().encode(parsed.href).length <= 65536 ? parsed.href : null;
}

class Page {
  visible = false;
  pending = [];
  zoom = 100;
  scale = 1;
  // The load that goes on is not to come here. However Gecko says that it has ended, the page that is there stays.
  halted = false;
  emptying = 0;
  next = null;
  facts = { title: '', loading: true, icon: null, missing: null };

  constructor(owner, open) {
    this.owner = owner;
    this.id = open.page;
    this.agent = open.agent === true;
    this.facts.url = open.url;
    this.win = Services.ww.openWindow(owner.win, 'chrome://coy/content/page.xhtml', '_blank', 'chrome,dialog=no,resizable', null);
    this.win.addEventListener('load', () => {
      if (this.closed) return;
      try {
        this.win.browserDOMWindow = new Windows(this);
        this.attach(this.win.document.getElementById('page'));
        this.frames = new Frames(this);
        this.resize(open);
        if (!this.dead) this.navigate(open.url);
        for (const message of this.pending) {
          try {
            this.handle(message);
          } catch (error) {
            this.owner.fail(this.id, error);
          }
        }
      } catch (error) {
        this.owner.fail(this.id, error);
      } finally {
        this.pending = null;
      }
    }, { once: true });
  }

  send(type, fields = {}) {
    if (this.closed) return;
    // Keep a document's strings within the receiving side's limits, even for
    // addresses assembled by script and malformed links in SVG documents.
    if (type === 'opens' || type === 'leads') {
      const url = address(fields.url);
      if (!url) return;
      fields = { url };
    } else if (type === 'menu') {
      fields = { ...fields, link: address(fields.link), picture: address(fields.picture) };
    } else if (type === 'facts') {
      const url = address(fields.url) || address(URL.parse(fields.url)?.origin) || 'about:blank';
      const icon = address(fields.icon);
      fields = { ...fields, url, icon: icon?.startsWith('data:image/png;base64,') ? icon : null };
    }
    this.owner.send({ ...fields, type, page: this.id });
  }

  attach(browser) {
    this.browser = browser;
    byBrowser.set(browser, this);
    browser.addEventListener('pagetitlechanged', () => this.update());
    browser.addEventListener('DOMWindowClose', event => event.preventDefault());
    browser.addEventListener('oop-browser-crashed', event => {
      if (event.isTopFrame !== false && this.browser === browser) this.fail('The page process ended.');
    });
    browser.docShellIsActive = this.visible;
    browser.fullZoom = this.scale * this.zoom / 100;
    browser.addProgressListener(this);
    this.questions = new Questions(this);
    this.input = new Input(this);
  }

  fail(why = 'Gecko could not handle the page.') {
    if (this.closed || this.dead) return;
    this.dead = true;
    try {
      this.questions?.close();
      this.input?.close();
      this.frames?.blank(true);
    } catch (error) {
      console.error(error);
    }
    this.send('failed', { why });
  }

  close() {
    this.questions?.close();
    this.closed = true;
    this.frames?.close();
    if (this.browser) {
      byBrowser.delete(this.browser);
      if (!this.dead) {
        this.input.close();
        this.browser.removeProgressListener(this);
      }
    }
    this.win.browserDOMWindow = null;
    this.win.close();
  }

  resize(size) {
    const { width, height, scale } = size;
    // The chrome widget stays at one device pixel per pixel, even on a second screen.
    this.scale = scale;
    this.win.resizeTo(width, height);
    if (!this.dead) this.browser.fullZoom = scale * this.zoom / 100;
    this.frames.resize(size);
  }

  /** The page wants a window of its own. Which site asked decides what the new one is sent, such as strict cookies. */
  opens(url, asker) {
    const { askers } = this.owner;
    url = address(url);
    // Each announced window needs its own principal, even two for the same address.
    if (this.closed || this.dead || !url || !asker) return;
    if (!this.alone && !askers.add(this.id, url, asker)) return;
    this.send('opens', { url });
  }

  navigate(url, replacement = false) {
    if (!replacement) this.replacing = this.halted = false;
    if (!allowed(url)) return this.send('leads', { url });
    if (this.dead) {
      byBrowser.delete(this.browser);
      const next = this.browser.cloneNode(false);
      this.browser.replaceWith(next);
      this.dead = false;
      this.attach(next);
      this.frames.blank(false);
      if (this.dead) return;
    }
    // An address that no page asked for comes from the person. It is loaded as Firefox loads one from its address bar. With a principal
    // of nobody it would count as a link from another site, and a site with strict cookies would show the person as signed out.
    const asker = this.owner.askers.take(url);
    this.browser.loadURI(Services.io.newURI(url), {
      triggeringPrincipal: asker ?? Services.scriptSecurityManager.getSystemPrincipal(),
      loadFlags: replacement ? Ci.nsIWebNavigation.LOAD_FLAGS_REPLACE_HISTORY : 0,
    });
  }

  origin() {
    const global = this.browser?.browsingContext?.currentWindowGlobal;
    const principal = global?.documentPrincipal;
    if (this.dead || !global?.isCurrentGlobal || !principal?.isContentPrincipal || !/^https?:/.test(global.documentURI?.spec)) return null;
    return principal.originNoSuffix;
  }

  revoke() {
    if (!this.share) return;
    this.work(false, false);
    try { this.share.actor?.sendAsyncMessage('unshare'); } catch { /* The old global may already be gone. */ }
    this.share = null;
  }

  check(origin = this.origin()) {
    if (!this.share) return false;
    if (origin === this.share.origin) return true;
    this.revoke();
    this.send('left');
    return false;
  }

  install() {
    if (!this.check()) return;
    const share = this.share;
    const actor = this.browser.browsingContext.currentWindowGlobal.getActor('CoyPage');
    if (share.actor === actor) return;
    share.actor = actor;
    actor.sendQuery('share', { origin: share.origin, web: share.web }).then(ok => {
      if (!ok && this.share === share && share.actor === actor) this.check(null);
    }).catch(() => {
      if (this.share === share && share.actor === actor && !this.facts.loading) this.check(null);
    });
  }

  work(on, input) {
    if (!this.share && !this.agent) return;
    this.working = on;
    this.browser.docShellIsActive = this.visible || on;
    if (on && input && !this.restore) {
      const win = Services.focus.activeWindow;
      this.restore = { win, page: [...this.owner.pages.values()].find(page => page.win === win), focused: this.input.focused };
      this.input.focus(true);
    } else if ((!on || !input) && this.restore) {
      const { win, page, focused } = this.restore;
      this.restore = null;
      const returnTo = Services.focus.activeWindow === this.win && win && win !== this.win && !win.closed;
      if (!focused) this.input.focus(false);
      if (returnTo && page?.input?.focused) page.input.focus(true);
      else if (returnTo) win.focus();
    }
    if (!on && !this.visible) this.frames.visible(false);
  }

  async ask({ id, text, web = true }) {
    try {
      const global = this.browser.browsingContext.currentWindowGlobal;
      if ((!this.agent && !this.check()) || this.dead || !global) throw new Error();
      const share = this.share;
      const answer = await global.getActor('CoyPage').sendQuery('ask', { text, web, origin: share?.origin });
      if (share && (this.share !== share || !this.check())) return;
      if (!global.isCurrentGlobal || typeof answer !== 'string') throw new Error();
      const bytes = new TextEncoder().encode(JSON.stringify(answer)).length;
      if (bytes > 1024 * 1024 - 256) return this.send('told', { id, error: 'The result is too large for Gecko.' });
      this.send('told', { id, text: answer });
    } catch {
      this.send('told', { id, error: 'Gecko could not run the page agent in this document.' });
    }
  }

  handle(message) {
    if (!this.frames) return this.pending?.push(message);
    if (message.type === 'share') {
      this.revoke();
      if (!this.agent && message.origin) {
        this.share = { origin: message.origin, web: message.web };
        this.install();
      }
      return;
    }
    if (message.shared && !this.check()) return;
    if (message.type === 'working') return this.work(message.on, message.input);
    if (message.type === 'focus') this.restore = null;
    if (this.emptying && ['navigate', 'reload', 'back', 'forward'].includes(message.type)) {
      this.next = message;
      return this.update({ loading: true });
    }
    switch (message.type) {
      case 'ask': return this.ask(message);
      case 'picture':
        if ((this.agent || this.check()) && !this.frames.waiting) {
          this.frames.capture = message.capture;
          this.frames.showing = true;
          this.frames.whole();
        }
        return;
      case 'navigate': return this.navigate(message.url);
      case 'reload': return this.dead || this.facts.missing ? this.navigate(this.facts.url) : this.browser.reload();
      case 'resize': return this.resize(message);
      case 'visible':
        this.visible = message.on;
        if (!this.visible) this.input?.stopCopy();
        this.browser.docShellIsActive = this.visible || this.working;
        this.alone = this.agent && message.alone;
        return this.frames.visible(this.visible && !this.alone);
      case 'seen': return this.frames.seen(message.number);
    }
    if (this.dead) return;
    switch (message.type) {
      case 'back': return this.browser.goBack(false);
      case 'forward': return this.browser.goForward();
      case 'stop':
        this.halted = true;
        return this.browser.stop();
      case 'zoom':
        this.zoom = message.percent;
        this.browser.fullZoom = this.scale * message.percent / 100;
        return;
      case 'scrollTo': return this.browser.browsingContext.currentWindowGlobal?.getActor('CoyPage').sendAsyncMessage('scrollTo', message);
      case 'answer': case 'choose': case 'picked': case 'edit': case 'leave': return this.questions.handle(message);
      default: return this.input.handle(message);
    }
  }

  leads(url) {
    if (url !== this.wanted) {
      this.halted = false;
      this.send('leads', { url });
    }
    this.wanted = url;
  }

  update(changes = {}) {
    if (this.closed || this.dead) return;
    const browser = this.browser;
    Object.assign(this.facts, { back: browser.canGoBackIgnoringUserInteraction, forward: browser.canGoForward }, changes);
    this.facts.title = this.facts.missing ? '' : (browser.contentTitle || '').slice(0, 1024).toWellFormed();
    const now = JSON.stringify(this.facts);
    if (now !== this.last) this.send('facts', this.facts);
    this.last = now;
  }

  missing(uri, reason) {
    if (this.halted || !uri || !['http', 'https'].includes(uri.scheme) || (this.facts.missing && !this.facts.loading)) return;
    this.check(null);
    this.frames.blank(true);
    this.update({ url: uri.spec, loading: false, icon: null, missing: { at: new URL(uri.spec).origin, why: reason } });
    this.replacing = true;
    this.win.setTimeout(() => {
      if (this.closed || this.dead || !this.replacing || !this.facts.missing) return;
      this.emptying = this.win.setTimeout(() => this.emptied(), 1000);
      this.navigate('about:blank', true);
    }, 0);
  }

  // The empty page would still take the place of an address that is loaded before it is there. So what comes meanwhile waits.
  emptied() {
    if (!this.emptying) return;
    this.win.clearTimeout(this.emptying);
    this.emptying = 0;
    const next = this.next;
    this.next = null;
    if (next && !this.closed) this.handle(next);
  }

  QueryInterface = ChromeUtils.generateQI(['nsIWebProgressListener', 'nsISupportsWeakReference']);
  onProgressChange() {}
  onStatusChange() {}
  onSecurityChange() {}
  onContentBlockingEvent() {}

  onLocationChange(web, request, uri, flags) {
    if (!web.isTopLevel || this.closed || this.dead) return;
    if (flags & progress.LOCATION_CHANGE_ERROR_PAGE) {
      this.check(null);
      this.missing(uri, 'other');
      return;
    }
    if (this.replacing && uri.spec === 'about:blank') return;
    this.replacing = false;
    if (!allowed(uri.spec)) {
      this.check(null);
      this.leads(uri.spec);
      this.browser.stop();
      return;
    }
    const origin = this.origin();
    this.send('document', { loaded: !(flags & progress.LOCATION_CHANGE_SAME_DOCUMENT), origin });
    if (this.check(origin)) this.install();
    this.frames.blank(false);
    this.update({ url: uri.spec, missing: null, ...(flags & progress.LOCATION_CHANGE_SAME_DOCUMENT ? {} : { icon: null }) });
  }

  onStateChange(web, request, flags, status) {
    if (!web.isTopLevel || !(flags & progress.STATE_IS_WINDOW) || this.closed || this.dead) return;
    const uri = request?.QueryInterface(Ci.nsIChannel).URI;
    if (this.replacing && uri?.spec === 'about:blank') {
      if (flags & progress.STATE_STOP) this.win.setTimeout(() => this.emptied(), 0);
      return;
    }
    if (flags & progress.STATE_START) {
      // Gecko shows its own page (about:neterror, about:certerror) for one that fails. What failed is told at stop.
      if (uri && uri.scheme !== 'about') this.leads(uri.spec);
      this.update({ loading: true });
    }
    if (flags & progress.STATE_STOP) {
      if (!this.agent) this.send('origin', { origin: this.origin() });
      this.wanted = null;
      // ESR 153 reports a proxy 421 at stop but does not export its nsresult in Components.results.
      const misdirected = Cr.NS_ERROR_PROXY_MISDIRECTED_REQUEST ?? 0x804b058d;
      const cancelled = [Cr.NS_BINDING_ABORTED, Cr.NS_BINDING_REDIRECTED, Cr.NS_BINDING_RETARGETED, misdirected];
      if (!Components.isSuccessCode(status) && !cancelled.includes(status)) {
        this.missing(uri, why(status));
      }
      this.update({ loading: false });
    }
  }
}

// Never give an opener a reference to a chrome window.
class Windows {
  constructor(page) { this.page = page; }
  QueryInterface = ChromeUtils.generateQI(['nsIBrowserDOMWindow']);
  get tabCount() { return 1; }
  canClose() { return true; }
  createContentWindow(...asked) { return this.openURI(...asked); }
  createContentWindowInFrame(uri, params, where, flags) { return this.openURI(uri, null, where, flags, params?.triggeringPrincipal); }
  openURIInFrame(uri, params, where, flags) { return this.openURI(uri, null, where, flags, params?.triggeringPrincipal); }
  openURI(uri, info, where, flags, asker) {
    if (uri) this.page.opens(uri.spec, asker ?? this.page.browser.contentPrincipal);
    return null;
  }
}
