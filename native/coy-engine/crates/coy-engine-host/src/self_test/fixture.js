const byId = id => document.getElementById(id);
const run = location.search.slice(1);
// Keep the event order even when fetch uses several connections.
let pending = Promise.resolve();
function report(message) {
  pending = pending.catch(() => {}).then(() => fetch('/report', {method: 'POST', body: run + ' ' + message}));
}
function size() {
  report(`resize ${innerWidth} ${innerHeight} ${devicePixelRatio}`);
}
addEventListener('resize', size);
addEventListener('scroll', () => {
  byId('counter').textContent = scrollY;
  report('scroll ' + scrollY);
});
addEventListener('click', e => {
  report(`click ${e.clientX} ${e.clientY} ${document.activeElement.id}`);
});
for (const id of ['field', 'area']) {
  const el = byId(id);
  el.oninput = () => report(`${id} input ${el.value}`);
  el.onkeydown = e => report(`${id} keydown ${e.key}`);
  for (const type of ['compositionstart', 'compositionupdate', 'compositionend']) {
    el.addEventListener(type, e => report(`${id} ${type} ${e.data}`));
  }
}
byId('motion').onclick = () => {
  const on = byId('bar').classList.toggle('moving');
  byId('field').blur();
  byId('area').blur();
  report('animation ' + on);
};
byId('clear').onclick = () => {
  byId('field').value = byId('area').value = '';
  report('cleared');
};
byId('read').onclick = () => {
  for (const id of ['field', 'area']) report(`${id} value ${byId(id).value}`);
  report('read');
};
// What the adapter switches on in Servo: the names, and one use of each that shows more than a name.
function features() {
  const missing = ['IntersectionObserver', 'CompositionEvent', 'FontFace'].filter(name => !(name in window));
  if (missing.length) return report('features without ' + missing.join(' '));
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('#ratio { left: 301px }');
  document.adoptedStyleSheets = [sheet];
  const { left, height } = byId('ratio').getBoundingClientRect();
  const fonts = typeof document.fonts.load;
  // Windows has a variable font of its own. Where it is used as one, its bold letters are wider. Elsewhere the two are of another font.
  const width = weight => {
    const text = Object.assign(document.createElement('span'), { textContent: 'Hamburg' });
    text.style.cssText = `position: fixed; visibility: hidden; width: auto; font: ${weight} 40px Bahnschrift, monospace`;
    document.body.append(text);
    const { width } = text.getBoundingClientRect();
    text.remove();
    return Math.round(width);
  };
  report(`features weights ${width(300)} ${width(700)}`);
  new IntersectionObserver(([{ isIntersecting }], observer) => {
    observer.disconnect();
    report(`features seen ${isIntersecting} left ${left} height ${height} fonts ${fonts}`);
  }).observe(byId('ratio'));
}
addEventListener('load', () => {
  report('load');
  features();
  size();
  try {
    if (run === '1') {
      document.cookie = 'persistent=yes; Max-Age=3600; Path=/';
      document.cookie = 'session=yes; Path=/';
    }
    if (run === '3') document.cookie = 'crash=yes; Max-Age=3600; Path=/';
    report('cookie ' + document.cookie);
  } catch { report('cookie unavailable'); }
  try {
    if (run === '1') localStorage.setItem('probe', 'saved');
    report('localStorage ' + localStorage.getItem('probe'));
  } catch { report('localStorage unavailable'); }
});

if (run === 'agent') {
  const result = document.createElement('p');
  const list = document.createElement('select');
  list.innerHTML = '<option>blue</option><option>green</option>';
  list.style = 'position:fixed;left:700px;top:200px';
  result.style = 'position:fixed;left:700px;top:250px';
  // Below the first screen, where only an agent that brings it into view can press it.
  const agree = document.createElement('input');
  agree.type = 'checkbox';
  agree.ariaLabel = 'Agree';
  agree.style = 'position:absolute;left:200px;top:3000px;width:30px;height:30px';
  document.body.append(list, result, agree);
  byId('read').onclick = event => {
    if (event.isTrusted) result.textContent = `clicked ${byId('field').value}`;
  };
  list.onchange = () => {
    result.textContent += ` chose ${list.value}`;
    if (list.value === 'green') document.querySelector('.corner').style.background = '#29b85c';
  };
}

// For the step `hint` alone: the other runs count and name the fields that they find.
if (run === '1') {
  const hint = document.createElement('input');
  hint.id = 'hint';
  hint.placeholder = 'oooooo';
  hint.style.top = '500px';
  document.body.append(hint);
}

if (run === 'share') {
  const password = document.createElement('input');
  password.type = 'password';
  password.style.top = '340px';
  password.onfocus = () => { document.title = 'Password focused'; };
  password.oninput = () => {
    if (password.value === 'iris') document.title = 'Password ready';
  };
  const result = document.createElement('p');
  result.style = 'position:fixed;left:600px;top:200px';
  const link = document.createElement('a');
  link.style = 'position:fixed;left:620px;top:300px';
  link.href = `http://localhost:${location.port}/?return`;
  link.textContent = 'Leave';
  document.body.append(password, result, link);
  byId('read').onclick = event => {
    if (event.isTrusted) result.textContent = `clicked ${byId('field').value}`;
  };
}

if (run === 'keys') {
  const field = byId('field');
  const password = document.createElement('input');
  password.type = 'password';
  password.style.top = '420px';
  document.body.append(password);
  password.onfocus = () => { if (!password.value) document.title = 'Password focused'; };
  let released = false;
  let composed = false;
  let keysUp = '';
  field.onmouseup = () => { released = true; };
  field.oninput = () => { document.title = 'Agent input'; };
  field.onkeyup = event => {
    document.title = released && field.value === 'a' && event.key === 'a' && !password.value ? 'Agent released a' : 'Wrong key';
  };
  const check = () => {
    const complete = password.value === 'hunter2-paste-한' && keysUp === 'hunter2' && composed && !field.value;
    document.title = complete ? 'Password complete' : `Password length ${password.value.length}`;
  };
  password.oninput = check;
  password.onkeyup = event => { keysUp += event.key; check(); };
  password.addEventListener('compositionend', event => { composed = event.data === '한'; check(); });
}
