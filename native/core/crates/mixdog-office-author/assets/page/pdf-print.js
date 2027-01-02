// Gecko discards margin boxes when it parses a sheet. Read the source, including imported sheets.
async function marginBox() {
  const seen = new Set();
  async function visit(sheet) {
    if (!sheet || seen.has(sheet)) return;
    seen.add(sheet);
    const source = sheet.href ? await (await fetch(sheet.href)).text() : sheet.ownerNode?.textContent;
    const tokens = (source || '').match(/\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[@\w-]+|[^\s]/g) || [];
    const stack = [];
    let rule = '', content = false;
    for (const token of tokens) {
      if (token.startsWith('/*')) continue;
      const word = token.toLowerCase();
      if (word.startsWith('@')) rule = word;
      if (word === '{') { stack.push(rule); rule = ''; }
      if (word === '}') { stack.pop(); content = false; }
      if (word === ';') rule = '';
      if (content && ![':', '""', "''"].includes(word)) {
        if (!['none', 'normal', 'initial', 'unset', ';'].includes(word)) return stack.at(-1);
        content = false;
      }
      if (word === 'content' && stack.at(-2) === '@page' && stack.at(-1).startsWith('@')) content = true;
    }
    for (const rule of sheet.cssRules) {
      if (rule instanceof CSSImportRule) {
        const box = await visit(rule.styleSheet);
        if (box) return box;
      }
    }
  }
  for (const sheet of document.styleSheets) {
    const box = await visit(sheet);
    if (box) return box;
  }
  return null;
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
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node.nodeType === Node.TEXT_NODE) {
      parts.push(node.data);
    } else if (node.localName === 'li' && node.parentNode.localName === 'ol') {
      const list = node.parentNode;
      const start = list.reversed && !list.hasAttribute('start') ? list.children.length : list.start;
      const n = node.hasAttribute('value') ? node.value : (counters.get(list) ?? start);
      counters.set(list, n + (list.reversed ? -1 : 1));
      if (getComputedStyle(node).listStyleType === 'decimal') parts.push(`${n}. `);
    }
  }
  // innerText already excludes display:none and visibility:hidden, but not opacity:0.
  const heads = [...document.querySelectorAll('h1,h2,h3')].filter(visible);
  for (const e of document.body.querySelectorAll('*')) {
    if (!visible(e) && getComputedStyle(e).opacity === '0') hidden.push([e, e.getAttribute('style')]);
  }
  for (const [e] of hidden) e.style.setProperty('display', 'none', 'important');
  const shown = visible(document.body) ? document.body.innerText : '';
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
      'width:2px!important;height:2px!important;color:transparent!important;';
    box.append(a);
  }
  if (heads.length) document.body.append(box);
}
