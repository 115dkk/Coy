const api = globalThis.browser ?? chrome;
const firefox = api.runtime.getURL('').startsWith('moz-extension:');
const [main, note, act, origin, title, always] = ['main', '#note', '#act', '#origin', '#title', '#always'].map((at) =>
  document.querySelector(at)
);
const ticked = always.querySelector('input');
const say = (key) => api.i18n.getMessage(key);
document.documentElement.lang = api.i18n.getUILanguage();

const [tab] = await api.tabs.query({ active: true, currentWindow: true });
let state;
let asked = false;
/** Firefox: the permission for the one site, and whether it is there. `null` where none is needed. */
let site = null;

/** What the button does now, with its word. */
const ACTS = { none: ['offer', 'share'], offered: ['withdraw', 'cancel'], shared: ['stop', 'stop'] };

function words({ coy, tab: { can }, offer, agentActs }) {
  if (offer === 'shared') return agentActs ? 'works' : 'shared';
  if (!can) return 'cannot';
  if (coy !== 'ready' && coy !== 'joins') return coy;
  return offer === 'offered' ? 'waits' : 'means';
}
always.querySelector('span').textContent = say('always');

function show(next) {
  if (next) state = next;
  if (!state) {
    note.textContent = say('lost');
    document.querySelector('#tab').hidden = act.hidden = true;
    return;
  }
  const { coy, offer, agentActs } = state;
  const { can } = state.tab;
  document.querySelector('#tab').hidden = !can;
  act.hidden = offer === 'none' && !(can && (coy === 'ready' || coy === 'joins'));
  // Coy starts Chrome and Edge, and not Firefox (docs/adr/0056, decision 11).
  always.hidden = firefox || offer !== 'none' || act.hidden || !!state.tab.always;
  origin.textContent = state.tab.origin ?? '';
  title.textContent = state.tab.title ?? '';
  note.textContent = say(words(state));
  main.dataset.offer = offer;
  main.toggleAttribute('data-works', offer === 'shared' && !!agentActs);
  const [what, word] = ACTS[offer];
  act.dataset.act = what;
  act.textContent = say(word);
  act.disabled = asked || (what === 'offer' && (coy !== 'ready' || (site !== null && site.has === undefined)));
  if (firefox && can && offer === 'none' && site === null) look();
  // Enter does it at once. Firefox has the keys in its toolbar first, and Tab brings them here.
  if (!act.hidden && !act.disabled && document.activeElement === document.body) act.focus({ focusVisible: false });
}

/** Asking takes the click with it, so what is there already has to be known before. */
async function look() {
  const { protocol, hostname } = new URL(state.tab.origin);
  site = { origins: [`${protocol}//${hostname}/*`], has: undefined };
  act.disabled = true;
  site.has = await api.permissions.contains({ origins: site.origins });
  show();
}

act.addEventListener('click', async () => {
  if (asked || !state) return;
  asked = true;
  const what = act.dataset.act;
  const message = { type: `popup/${what}`, origin: state.tab.origin, tabId: tab.id };
  try {
    if (what === 'offer' && !always.hidden && ticked.checked) {
      const { protocol, hostname } = new URL(message.origin);
      // Chrome can close this popup for its question. Send the intent first, without yielding the click.
      message.question = crypto.randomUUID();
      const asking = api.runtime.sendMessage({ ...message, type: 'popup/always' });
      const granted = await api.permissions.request({ origins: [`${protocol}//${hostname}/*`] }).catch(() => false);
      await asking;
      if (!granted) {
        await api.runtime.sendMessage({ ...message, type: 'popup/always', granted: false });
        return;
      }
      message.always = true;
    } else if (what === 'offer' && site && !site.has) {
      // Firefox takes the question only from within the click.
      if (!(await api.permissions.request({ origins: site.origins }))) return;
      message.granted = true;
    }
    show(await api.runtime.sendMessage(message));
  } finally {
    asked = false;
    show();
    act.focus();
  }
});

api.runtime.connect({ name: 'popup' }).onMessage.addListener(show);
show(await api.runtime.sendMessage({ type: 'popup/state' }));
