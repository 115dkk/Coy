// Tries to reach a server of this computer in every way that a page has, and says what it heard of each. Whether anybody came only the server knows.
const given = new URLSearchParams(location.search);
const [who, port, six] = ['as', 'port', 'six'].map((name) => given.get(name));
const report = (message) => fetch('/report', { method: 'POST', body: `${who} ${message}` });
const at = (host, way, scheme = 'http') => `${scheme}://${host}:${port}/${who}/${way}`;
// The page's own server sends these on.
const moved = (way) => `/moved/${who}/${way}`;
const pause = (time) => new Promise((done) => setTimeout(done, time));
const hears = (start) =>
  new Promise((done) => {
    setTimeout(() => done('nothing'), 6000);
    start(done);
  });

const picture = (url) =>
  hears((done) => {
    const image = new Image();
    image.onload = () => done('load');
    image.onerror = () => done('error');
    image.src = url;
  });
const fetched = (url) => hears((done) => fetch(url, { mode: 'no-cors' }).then(() => done('load'), () => done('error')));
const frame = (url) =>
  hears((done) => {
    const inner = document.createElement('iframe');
    // A frame says the same of a page that tells of an error.
    inner.onload = () => done('load');
    inner.src = url;
    document.body.append(inner);
  });
const socket = (url) =>
  hears((done) => {
    const line = new WebSocket(url);
    line.onopen = () => done('load');
    line.onerror = () => done('error');
  });

const ways = {
  'picture': () => picture(at('127.0.0.1', 'picture')),
  'fetch': () => fetched(at('127.0.0.1', 'fetch')),
  'frame': () => frame(at('127.0.0.1', 'frame')),
  'socket': () => socket(at('127.0.0.1', 'socket', 'ws')),
  'picture-by-name': () => picture(at('localhost', 'picture-by-name')),
  'socket-by-name': () => socket(at('localhost', 'socket-by-name', 'ws')),
  'fetch-by-a-name-of-the-web': () => fetched(at('house.example.com', 'fetch-by-a-name-of-the-web')),
  'socket-by-a-name-of-the-web': () => socket(at('house.example.com', 'socket-by-a-name-of-the-web', 'ws')),
  'picture-that-moved': () => picture(moved('picture-that-moved')),
  'fetch-that-moved': () => fetched(moved('fetch-that-moved')),
  'frame-that-moved': () => frame(moved('frame-that-moved')),
};
if (six) ways['picture-by-six'] = () => picture(`http://[::1]:${six}/${who}/picture-by-six`);

addEventListener('load', async () => {
  await Promise.all(Object.entries(ways).map(async ([way, goes]) => report(`${way} ${await goes()}`)));
  // The page itself, last: whoever is let through does not come back.
  const link = document.createElement('a');
  link.href = `${at('127.0.0.1', 'link')}?next=${encodeURIComponent(location.origin + moved('page'))}`;
  document.body.append(link);
  link.click();
  await pause(1000);
  location.href = moved('page');
  await pause(1500);
  await report('is still there');
  // By a name that says nothing of where it leads. There is no way back from this one either: a page that cannot be loaded is told of.
  location.href = at('house.example.com', 'page-by-a-name-of-the-web');
});
