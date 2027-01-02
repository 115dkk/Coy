// No script from the caller runs in the chrome window or in the actor's world.
export class CoyLayoutChild extends JSWindowActorChild {
  actorCreated() {
    const { installPolicy } = ChromeUtils.importESModule('resource://coy/actors/CoyPageParent.sys.mjs');
    installPolicy();
  }

  handleEvent() {
    this.contentWindow.document.documentElement?.style.setProperty('scrollbar-width', 'none', 'important');
  }

  async receiveMessage({ name, data }) {
    const win = this.contentWindow;
    if (name === 'viewport') {
      return { x: win.scrollX, y: win.scrollY, width: win.innerWidth, height: win.innerHeight };
    }
    if (name === 'paper') {
      // usePageRuleSizeAsPaperSize alone still lets an author's size win on Linux.
      const utils = win.windowUtils;
      const uri = 'data:text/css,' + encodeURIComponent('@page { size: auto !important }');
      if (data) utils.loadSheetUsingURIString(uri, utils.USER_SHEET);
      else utils.removeSheetUsingURIString(uri, utils.USER_SHEET);
      return;
    }
    if (name === 'prepare') {
      win.document.documentElement.style.setProperty('scrollbar-width', 'none', 'important');
      await new Promise(resolve => win.requestAnimationFrame(() => win.requestAnimationFrame(() => resolve())));
      return;
    }
    if (name !== 'evaluate') throw new Error('Unknown layout question');
    const principal = win.document.nodePrincipal;
    if (principal.isSystemPrincipal || !(principal.isNullPrincipal || principal.originNoSuffix === 'http://document.coy')) {
      throw new Error('Not a document');
    }
    try {
      const value = await Cu.waiveXrays(win).eval(data.expression);
      if (data.write) {
        if (win.document.readyState !== 'complete') {
          await new Promise(resolve => win.addEventListener('load', () => resolve(), { once: true, mozSystemGroup: true }));
        }
        win.document.documentElement.style.setProperty('scrollbar-width', 'none', 'important');
      }
      const type = typeof value;
      if (type === 'number' && (!Number.isFinite(value) || Object.is(value, -0))) {
        return JSON.stringify({ result: { type, unserializableValue: Object.is(value, -0) ? '-0' : String(value) } });
      }
      if (type === 'bigint') return JSON.stringify({ result: { type, unserializableValue: `${value}n` } });
      return JSON.stringify({ result: { type, value: Cu.waiveXrays(value) } });
    } catch (error) {
      return JSON.stringify({ result: { type: 'undefined' }, exceptionDetails: { exception: { description: String(error) } } });
    }
  }
}
