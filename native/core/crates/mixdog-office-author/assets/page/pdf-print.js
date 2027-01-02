function cssString(token) {
  return token.slice(1, -1).replace(/\\(?:([\da-f]{1,6})\s?|\r?\n|(.))/gi, (_, hex, c) => {
    if (!hex) return c || '';
    const n = parseInt(hex, 16);
    return String.fromCodePoint(n > 0 && n <= 0x10ffff ? n : 0xfffd);
  });
}

// Intl rejects private-use, extlang and grandfathered tags that BCP 47 permits.
function language(tag) {
  const old = /^(?:en-gb-oed|i-(?:ami|bnn|default|enochian|hak|klingon|lux|mingo|navajo|pwn|tao|tay|tsu)|sgn-(?:be-fr|be-nl|ch-de))$/i;
  if (old.test(tag) || /^x(?:-[a-z0-9]{1,8})+$/i.test(tag)) return tag;
  const parts = tag.toLowerCase().split('-');
  if (!parts.every(s => /^[a-z0-9]{1,8}$/.test(s)) || !/^[a-z]{2,8}$/.test(parts[0])) return '';
  let i = 1;
  if (parts[0].length <= 3) while (i <= 3 && /^[a-z]{3}$/.test(parts[i])) i++;
  if (/^[a-z]{4}$/.test(parts[i])) i++;
  if (/^(?:[a-z]{2}|[0-9]{3})$/.test(parts[i])) i++;
  const used = new Set();
  while (i < parts.length && /^(?:[a-z0-9]{5,8}|[0-9][a-z0-9]{3})$/.test(parts[i])) {
    if (used.has(parts[i])) return '';
    used.add(parts[i++]);
  }
  while (i < parts.length) {
    const key = parts[i++];
    if (key.length !== 1 || used.has(key) || i === parts.length) return '';
    if (key === 'x') break;
    used.add(key);
    if (parts[i].length < 2) return '';
    while (i < parts.length && parts[i].length > 1) i++;
  }
  return tag;
}

function printText() {
  const visible = e => e.checkVisibility({opacityProperty: true, visibilityProperty: true});
  const parts = [], hidden = [];
  // The decimal marker of an ordered list can have its own subset in the PDF.
  const counters = new Map();
  const numbers = new Map();
  function count(style) {
    for (const [key, initial] of [['counterReset', 0], ['counterSet', 0], ['counterIncrement', 1]]) {
      if (style[key] === 'none') continue;
      for (const [, name, n] of style[key].matchAll(/([^\s]+)(?:\s+(-?\d+))?/g)) {
        const start = key === 'counterIncrement' ? numbers.get(name) ?? 0 : 0;
        numbers.set(name, start + Number(n ?? initial));
      }
    }
  }
  function generated(node, pseudo) {
    const style = getComputedStyle(node, pseudo);
    if (style.content === 'none' || style.content === 'normal') return;
    count(style);
    for (const [token, name] of style.content.matchAll(/"(?:\\.|[^"\\])*"|counter\(([\w-]+)\)/g)) {
      parts.push(name ? String(numbers.get(name) ?? 0) : cssString(token));
    }
  }
  function visit(node) {
    if (node.nodeType === Node.TEXT_NODE) return parts.push(node.data);
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    count(getComputedStyle(node));
    generated(node, '::before');
    if (node.localName === 'li' && node.parentNode.localName === 'ol') {
      const list = node.parentNode;
      const start = list.reversed && !list.hasAttribute('start') ? list.children.length : list.start;
      const n = node.hasAttribute('value') ? node.value : (counters.get(list) ?? start);
      counters.set(list, n + (list.reversed ? -1 : 1));
      if (getComputedStyle(node).listStyleType === 'decimal') parts.push(`${n}. `);
    }
    for (const child of node.childNodes) visit(child);
    generated(node, '::after');
  }
  visit(document.body);
  // innerText already excludes display:none and visibility:hidden, but not opacity:0.
  const heads = [...document.querySelectorAll('h1,h2,h3')].filter(visible);
  for (const e of document.body.querySelectorAll('*')) {
    if (!visible(e) && getComputedStyle(e).opacity === '0') hidden.push([e, e.getAttribute('style')]);
  }
  for (const [e] of hidden) e.style.setProperty('display', 'none', 'important');
  // innerText skips the control but would run the words on either side together.
  const spaces = [];
  for (const control of document.body.querySelectorAll('select,input,textarea')) {
    if (!visible(control)) continue;
    const space = document.createTextNode(' ');
    control.before(space);
    spaces.push(space);
  }
  const shown = visible(document.body) ? document.body.innerText : '';
  for (const space of spaces) space.remove();
  const headings = heads.map(h => ({level: Number(h.localName[1]), title: h.innerText.replace(/\s+/g, ' ').trim()}));
  for (const [e, style] of hidden) {
    if (style === null) e.removeAttribute('style');
    else e.setAttribute('style', style);
  }
  const lang = language(document.documentElement.lang);
  return {source: parts.join(''), shown, headings, title: document.title, lang};
}

// Empty links print as annotations without a text show. Use distinct positions even for identical headings.
function markHeadings(columns) {
  const box = document.createElement('div');
  const markers = box.attachShadow({mode:'closed'});
  const reset = 'all:initial!important;position:absolute!important;';
  box.style.cssText = reset + 'top:0!important;left:0!important;width:1px!important;height:1px!important;';
  const heads = [...document.querySelectorAll('h1,h2,h3')].filter(h => h.checkVisibility({opacityProperty:true, visibilityProperty:true}));
  for (const [i,h] of heads.entries()) {
    if (!h.id || document.getElementById(h.id) !== h) {
      let id = `coy-heading-${i}`;
      while (document.getElementById(id)) id += '-';
      h.id = id;
    }
    const a = document.createElement('a');
    a.href = location.href.split('#')[0] + '#' + encodeURIComponent(h.id);
    a.style.cssText = reset + `left:${4*(i%columns)}px!important;top:${4*Math.floor(i/columns)}px!important;` +
      'width:2.5px!important;height:1.5px!important;color:transparent!important;';
    markers.append(a);
  }
  if (heads.length) {
    const transform = getComputedStyle(document.documentElement).transform;
    if (transform !== 'none') {
      const inverse = new DOMMatrix(transform).inverse();
      if (inverse.is2D) box.style.setProperty('transform', inverse.toString(), 'important');
    }
    document.body.before(box);
  }
}
