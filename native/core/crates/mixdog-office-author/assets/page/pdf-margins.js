// Gecko drops margin boxes from the CSSOM. Keep strings and functions whole when splitting the source into rules.
function blocks(source, visit) {
  let start = 0, depth = 0, head, body;
  const tokens = /\/\*[\s\S]*?\*\/|"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|\\.|[{}();]/g;
  for (const match of source.matchAll(tokens)) {
    const token = match[0];
    if (token === '{' || token === '(') {
      if (!depth && token === '{') {
        head = source.slice(start, match.index).replace(/\/\*[\s\S]*?\*\//g, ' ').trim();
        body = match.index + 1;
      }
      depth++;
    } else if (token === '}' || token === ')') {
      if (!--depth && token === '}') {
        visit(head, source.slice(body, match.index));
        start = match.index + 1;
      }
    } else if (!depth && token === ';') {
      visit('', source.slice(start, match.index));
      start = match.index + 1;
    }
  }
  if (start < source.length) visit('', source.slice(start));
}

function boxContent(name, value) {
  if (/^(none|normal)$/i.test(value)) return [];
  const parts = [];
  const token = /^("(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*')|^counter\(\s*(pages?)\s*(?:,\s*([\w-]+)\s*)?\)/i;
  while (value) {
    const match = token.exec(value);
    if (!match) throw Error(`${name} asks for ${value}; use strings, counter(page) or counter(pages).`);
    parts.push(match[1] ? cssString(match[1]) : {counter: match[2].toLowerCase(), style: match[3] || 'decimal'});
    value = value.slice(match[0].length).trimStart();
  }
  return parts;
}

async function marginBox(frame) {
  const rules = [], seen = new Set();
  let active = false;
  function read(head, body) {
    if (/^@media\b/i.test(head) && matchMedia(head.slice(6)).matches) return blocks(body, read);
    if (!/^@page\b/i.test(head)) return;
    const selectors = head.slice(5).split(',').map(s => s.trim());
    let page = '';
    const boxes = [];
    blocks(body, (key, css) => {
      if (!key) { page += css + ';'; return; }
      const name = key.toLowerCase();
      if (!/^@(?:(?:top|bottom)-(?:left|center|right|left-corner|right-corner)|(?:left|right)-(?:top|middle|bottom))$/.test(name)) return;
      for (const selector of selectors) {
        if (selector && !/^:(first|left|right)$/i.test(selector)) throw Error(`@page ${selector} cannot place ${name}; use :first, :left or :right.`);
      }
      let style = '';
      blocks(css, (_, declaration) => {
        const match = /^\s*content\s*:\s*([\s\S]*?)\s*(!\s*important)?\s*$/i.exec(declaration);
        if (!match) { style += declaration + ';'; return; }
        const parts = boxContent(name, match[1]);
        if (parts.length && frame) throw Error(`${name} has no room on a designed page; put it inside the slide.`);
        active ||= parts.length > 0;
        boxes.push({name, parts, important: !!match[2]});
      });
      boxes.push({name, style});
    });
    for (const selector of selectors) rules.push({selector: selector.toLowerCase(), page, boxes});
  }
  async function visit(sheet) {
    if (!sheet || sheet.disabled || seen.has(sheet) || (sheet.media.length && !matchMedia(sheet.media.mediaText).matches)) return;
    seen.add(sheet);
    for (const rule of sheet.cssRules) if (rule instanceof CSSImportRule) await visit(rule.styleSheet);
    const source = sheet.href ? await (await fetch(sheet.href)).text() : sheet.ownerNode?.textContent;
    if (source) blocks(source.replace(/\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'/g, s => s.startsWith('/*') ? ' ' : s), read);
  }
  for (const sheet of document.styleSheets) await visit(sheet);
  const rank = r => r.selector === ':first' ? 2 : r.selector ? 1 : 0;
  return active ? rules.sort((a, b) => rank(a) - rank(b)) : null;
}

// The room of a side as CSS Paged Media 3 (5.3.2) shares it: a box that is not there takes none, and the middle one stands in the middle.
function shares(wants, room) {
  const [first, middle, last] = wants.map(w => w === undefined ? 0 : Math.max(w, 0.01));
  if (!middle) return [room * first / (first + last), 0, room * last / (first + last)];
  const center = room * middle / (middle + 2 * Math.max(first, last));
  return [(room - center) / 2, center, (room - center) / 2];
}

function boxRect(name, width, height, margin) {
  const [side, place, corner] = name.slice(1).split('-');
  const horizontal = side === 'top' || side === 'bottom';
  const {top, right, bottom, left} = margin;
  const x = horizontal ? place : side, y = horizontal ? side : place;
  const rect = {
    left: x === 'left' ? 0 : width - right, top: y === 'top' ? 0 : height - bottom, width: margin[x], height: margin[y],
    align: horizontal ? x : 'center', vertical: horizontal ? 'middle' : y,
  };
  // `start` and `room` of the side are shared once the boxes are laid out.
  if (!corner && horizontal) Object.assign(rect, {side, at: ['left','center','right'].indexOf(x), start: left, room: width - left - right});
  if (!horizontal) Object.assign(rect, {side, at: ['top','middle','bottom'].indexOf(y), start: top, room: height - top - bottom});
  return rect;
}

// Use text nodes for common folios so their spelling is also available to the letter solver.
function folio(value, style) {
  if (style === 'decimal') return String(value);
  if (style === 'decimal-leading-zero') return String(value).padStart(2, '0');
  let text = '';
  if (/^(upper|lower)-roman$/.test(style)) {
    if (value > 3999) return String(value);
    const units = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
    for (const [i, digit] of 'M CM D CD C XC L XL X IX V IV I'.split(' ').entries()) {
      text += digit.repeat(Math.floor(value / units[i]));
      value %= units[i];
    }
  } else if (/^(upper|lower)-(alpha|latin)$/.test(style)) {
    while (value) {
      text = String.fromCharCode(65 + (value - 1) % 26) + text;
      value = Math.floor((value - 1) / 26);
    }
  } else return null;
  return style.startsWith('lower') ? text.toLowerCase() : text;
}

// Keep the original sheets' bases for font URLs, but none of their body, background or pagination rules.
async function marginSheets(rules, total, width, height, margin) {
  const root = document.documentElement;
  const rtl = getComputedStyle(root).direction === 'rtl';
  function prune(sheet) {
    for (let i = sheet.cssRules.length - 1; i >= 0; i--) {
      const rule = sheet.cssRules[i];
      if (rule instanceof CSSImportRule && rule.styleSheet) prune(rule.styleSheet);
      else if (rule instanceof CSSMediaRule || rule instanceof CSSSupportsRule) prune(rule);
      else if (!(rule instanceof CSSFontFaceRule || rule instanceof CSSCounterStyleRule || (rule instanceof CSSStyleRule && rule.selectorText === ':root'))) {
        sheet.deleteRule(i);
      }
    }
  }
  const head = document.head, body = document.createElement('body');
  for (const style of document.body.querySelectorAll('style,link[rel=stylesheet]')) head.append(style);
  for (const sheet of document.styleSheets) prune(sheet);
  document.body.replaceWith(body);
  for (const child of [...root.children]) if (child !== head && child !== body) child.remove();
  const css = document.createElement('style');
  css.textContent = `@page{size:${width}px ${height}px;margin:0}
    html:root,body{display:block!important;margin:0!important;padding:0!important;border:none!important;background:transparent!important;
      transform:none!important;height:auto!important;width:auto!important;overflow:visible!important}
    section{position:relative;break-after:page;overflow:hidden;height:${height - 0.5}px;width:${width}px}
    section:last-child{break-after:auto}div{position:absolute;overflow:hidden}table{border-spacing:0;table-layout:fixed;width:100%;height:100%}
    td{padding:0;white-space:pre-wrap}.wants>table{table-layout:auto}`;
  head.append(css);
  const source = [], stylesUsed = new Set(), sides = [];
  for (let n = 1; n <= total; n++) {
    const side = (n % 2 === 1) !== rtl ? ':right' : ':left';
    const apply = rules.filter(r => !r.selector || r.selector === side || (n === 1 && r.selector === ':first'));
    const page = document.createElement('section');
    body.append(page);
    const style = document.createElement('div').style;
    style.cssText = apply.map(r => r.page).join(';');
    const edges = {...margin};
    for (const key of style) {
      if (key.startsWith('margin-') || key === 'size') continue;
      if (/^(font|color|line-height|letter-spacing|word-spacing|text-|direction|--)/.test(key)) page.style.setProperty(key, style.getPropertyValue(key));
    }
    for (const edge of Object.keys(edges)) {
      const key = 'margin-' + edge;
      if (style.getPropertyValue(key)) {
        page.style.setProperty(key, style.getPropertyValue(key));
        edges[edge] = parseFloat(getComputedStyle(page).getPropertyValue(key));
      }
    }
    page.style.margin = '';
    const boxes = new Map();
    for (const rule of apply) for (const box of rule.boxes) {
      const entry = boxes.get(box.name) || {style: ''};
      if (box.parts && (!entry.important || box.important)) Object.assign(entry, box);
      if (box.style) entry.style += box.style;
      boxes.set(box.name, entry);
    }
    const shared = {};
    for (const [name, box] of boxes) {
      if (!box.parts?.length) continue;
      const r = boxRect(name, width, height, edges);
      const frame = document.createElement('div');
      const wide = r.side === 'top' || r.side === 'bottom';
      frame.style.cssText = `left:${r.left}px;top:${r.top}px;width:${r.width}px;height:${r.height}px`;
      if (r.side) {
        frame.style[wide ? 'width' : 'height'] = 'max-content';
        frame.className = 'wants';
      }
      if (r.side) (shared[r.side] ||= {start: r.start, room: r.room, wide, frames: [,,,]}).frames[r.at] = frame;
      const table = document.createElement('table');
      const cell = table.insertRow().insertCell();
      cell.style.cssText = `text-align:${r.align};vertical-align:${r.vertical};${box.style}`;
      frame.append(table);
      page.append(frame);
      for (const part of box.parts) {
        if (typeof part === 'string') cell.append(part);
        else {
          const value = part.counter === 'page' ? n : total;
          const label = folio(value, part.style);
          if (label !== null) cell.append(label);
          else {
            const span = document.createElement('span');
            span.style.counterReset = `folio ${value}`;
            span.className = `style-${part.style}`;
            if (!stylesUsed.has(part.style)) {
              css.sheet.insertRule(`.${span.className}::before{content:counter(folio,${part.style})}`);
              stylesUsed.add(part.style);
            }
            cell.append(span);
          }
        }
      }
      source.push(cell.textContent);
    }
    sides.push(...Object.values(shared));
  }
  body.getBoundingClientRect();
  await document.fonts.ready;
  for (const side of sides) {
    side.wants = Array.from(side.frames, f => f && f.getBoundingClientRect()[side.wide ? 'width' : 'height']);
  }
  for (const {start, room, wide, frames, wants} of sides) {
    let from = start;
    for (const [i, share] of shares(wants, room).entries()) {
      if (frames[i]) {
        Object.assign(frames[i].style, wide ? {left: `${from}px`, width: `${share}px`} : {top: `${from}px`, height: `${share}px`});
        frames[i].className = '';
      }
      from += share;
    }
  }
  return source.join('\n');
}
