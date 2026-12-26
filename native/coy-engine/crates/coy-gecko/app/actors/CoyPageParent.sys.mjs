let lookup;

// External handlers are disabled even if this policy is never asked (for
// example for a link handled entirely by the document's own process).
export function installPolicy() {
  const contract = '@coy.invalid/document-policy;1';
  const policy = Ci.nsIContentPolicy;
  const registrar = Components.manager.QueryInterface(Ci.nsIComponentRegistrar);
  if (registrar.isContractIDRegistered(contract)) return;
  registrar.registerFactory(Services.uuid.generateUUID(), contract, contract, {
    QueryInterface: ChromeUtils.generateQI(['nsIFactory', 'nsIContentPolicy']),
    createInstance(iid) { return this.QueryInterface(iid); },
    shouldProcess() { return policy.ACCEPT; },
    shouldLoad(uri, info) {
      if (info.externalContentPolicyType !== policy.TYPE_DOCUMENT) return policy.ACCEPT;
      const bc = info.targetBrowsingContext;
      if (!bc?.isContent || bc.parent || ['http', 'https'].includes(uri.scheme) || uri.spec === 'about:blank') return policy.ACCEPT;
      // Gecko's own page for one that fails (about:neterror, about:certerror) is refused as well, but it is no place the page goes to.
      if (uri.scheme === 'about') return policy.REJECT_REQUEST;
      if (lookup) lookup(bc.embedderElement)?.leads(uri.spec);
      else bc.currentWindowGlobal?.getActor('CoyPage').sendAsyncMessage('leads', { url: uri.spec });
      return policy.REJECT_REQUEST;
    },
  });
  Services.catMan.addCategoryEntry('content-policy', contract, contract, false, true);
}

export function register(find) {
  lookup = find;
  const capture = { capture: true };
  const system = { mozSystemGroup: true };
  ChromeUtils.registerWindowActor('CoyPage', {
    parent: { esModuleURI: 'resource://coy/actors/CoyPageParent.sys.mjs' },
    child: {
      esModuleURI: 'resource://coy/actors/CoyPageChild.sys.mjs',
      events: {
        DOMDocElementInserted: capture, DOMContentLoaded: capture, pageshow: capture, pagehide: capture,
        DOMLinkAdded: capture, DOMLinkChanged: capture, scroll: capture, resize: capture, MozAfterPaint: capture,
        mousemove: system, contextmenu: system, auxclick: system, click: system, mousedown: system, keydown: system,
      },
    },
    allFrames: true,
    matches: ['http://*/*', 'https://*/*', 'about:blank'],
  });
}

export class CoyPageParent extends JSWindowActorParent {
  receiveMessage({ name, data }) {
    const bc = this.browsingContext;
    const page = lookup(bc.top.embedderElement);
    if (!page || page.dead || !this.manager.isCurrentGlobal) return null;
    if (name === 'damage' && bc === bc.top) page.frames.painted();
    if (name === 'extent' && bc === bc.top) {
      page.frames?.scrolled(data);
      // The next zoom may already have reached the parent.
      const { fullZoom, ...extent } = data;
      page.send(name, { ...extent, percent: Math.round(fullZoom * 100 / page.scale) });
    }
    if (name === 'icon' && bc === bc.top) page.update({ icon: data });
    if (name === 'cursor' || (name === 'leads' && bc === bc.top)) page.send(name, data);
    if (name === 'opens') page.opens(data.url, this.manager.documentPrincipal);
    if (name === 'dismiss') this.dismiss();
    if (name === 'choice' || name === 'menu') {
      this.dismiss();
      data.x = (data.x - page.win.mozInnerScreenX) / page.scale;
      data.y = (data.y - page.win.mozInnerScreenY) / page.scale;
      if (name === 'choice') {
        data.width /= page.scale;
        data.height /= page.scale;
      }
      return new Promise(resolve => {
        this.page = page;
        this.id = page.questions.ask(name, data, answer => {
          this.id = null;
          this.page = null;
          if (answer?.type === 'edit') page.input.edit(answer.edit);
          resolve(answer?.options ?? null);
        });
      });
    }
    return null;
  }

  dismiss() {
    if (this.id) this.page.questions.gone(this.id);
  }

  didDestroy() { this.dismiss(); }
}
