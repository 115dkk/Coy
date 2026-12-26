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
      case 'pagehide': return this.sendAsyncMessage('dismiss');
      case 'DOMLinkAdded': case 'DOMLinkChanged':
        if (this.top) this.icon();
        return;
      case 'MozAfterPaint': {
        const { left, top, right, bottom } = event.boundingClientRect;
        if (this.top && right > left && bottom > top) {
          const zoom = this.browsingContext.fullZoom;
          this.sendAsyncMessage('damage', { left: left * zoom, top: top * zoom, right: right * zoom, bottom: bottom * zoom });
        }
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

  icon() {
    const doc = this.document;
    let icon = doc.querySelector('link[rel~="icon" i]')?.href;
    if (!icon && /^https?:/.test(doc.URL)) icon = `${doc.location.origin}/favicon.ico`;
    if (!icon || icon.length > 16384 || !/^(?:https?:|data:image\/)/.test(icon) || icon === this.lastIcon) return;
    this.sendAsyncMessage('icon', icon);
    this.lastIcon = icon;
  }

  receiveMessage({ name, data }) {
    if (name !== 'scrollTo' || !this.top) return;
    const win = this.contentWindow;
    win.scrollTo({ left: win.scrollMinX + data.x, top: win.scrollMinY + data.y, behavior: 'instant' });
    this.extent(true);
  }

  extent(force = false) {
    if (!this.top) return;
    const win = this.contentWindow;
    const zoom = this.browsingContext.fullZoom;
    const viewWidth = win.innerWidth;
    const viewHeight = win.innerHeight;
    const extent = {
      x: win.scrollX - win.scrollMinX, y: win.scrollY - win.scrollMinY,
      width: win.scrollMaxX - win.scrollMinX + viewWidth, height: win.scrollMaxY - win.scrollMinY + viewHeight,
      viewWidth, viewHeight, percent: Math.round(zoom * 100),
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
    this.sendQuery('menu', {
      x: event.screenX, y: event.screenY, link: link?.length <= 65536 ? link : null,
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
