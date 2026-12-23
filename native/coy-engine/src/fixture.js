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
addEventListener('load', () => {
  report('load');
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
