import { installPickers } from 'resource://coy/modules/Pickers.sys.mjs';

const replies = { dialog: 'answer', choice: 'choose', files: 'picked', menu: 'edit' };
let nextId = 1;
let pageFor;

export class Questions {
  pending = new Map();

  constructor(page) {
    this.page = page;
  }

  ask(type, fields, callback) {
    const id = nextId++;
    if (this.closed) {
      callback(null);
    } else {
      this.pending.set(id, { reply: replies[type], callback });
      this.page.send(type, { ...fields, id });
    }
    return id;
  }

  handle(message) {
    const question = this.pending.get(message.id);
    if (!question || (message.type !== 'leave' && message.type !== question.reply)) return;
    this.pending.delete(message.id);
    question.callback(message.type === 'leave' ? null : message);
  }

  gone(id) {
    const question = this.pending.get(id);
    if (!question) return;
    this.pending.delete(id);
    this.page.send('gone', { id });
    question.callback(null);
  }

  close() {
    this.closed = true;
    for (const id of this.pending.keys()) this.gone(id);
  }
}

// Prompter.sys.mjs waits for the result of Prompt:Open, including for synchronous window methods.
// Keep each question with the document that opened it, not just its tab.
export class PromptParent extends JSWindowActorParent {
  pending = new Map();

  ask(type, fields) {
    const context = this.browsingContext;
    const page = pageFor(context.top.embedderElement);
    if (!page || page.questions.closed || !this.windowContext.isActiveInTab) return null;
    const questions = page.questions;
    return new Promise(resolve => {
      const id = questions.ask(type, fields, answer => {
        this.pending.delete(id);
        resolve(answer && this.manager?.isCurrentGlobal ? answer : null);
      });
      this.pending.set(id, questions);
    });
  }

  async receiveMessage({ name, data }) {
    if (name === 'Prompt:Hidden') return this.forceClosePrompts();
    if (name !== 'Prompt:Open') return undefined;
    // Gecko adds a suppression checkbox to repeated dialogs. There is no
    // checkbox on the wire, so leave it unchecked.
    const kind = data.inPermitUnload && data.promptType === 'confirmEx' ? 'confirm' : data.promptType.replace(/Check$/, '');
    let answer;
    if (!data.channel && ['alert', 'confirm', 'prompt'].includes(kind)) {
      // Bound both strings even if every character needs a JSON escape.
      const message = String(data.text ?? '').slice(0, 65536).toWellFormed();
      const value = kind === 'prompt' ? String(data.value ?? '').slice(0, 65536).toWellFormed() : null;
      answer = await this.ask('dialog', { kind, message, value });
    }
    const ok = answer?.accept === true;
    const result = { ok, checked: false, buttonNumClicked: ok ? 0 : 1 };
    if (ok && kind === 'prompt') result.value = answer.text ?? '';
    return result;
  }

  forceClosePrompts() {
    for (const [id, questions] of this.pending) questions.gone(id);
  }

  didDestroy() {
    this.forceClosePrompts();
  }
}

export function installQuestions(lookup) {
  pageFor = lookup;
  // A standalone application has no BrowserGlue to register Firefox's Prompt actor.
  ChromeUtils.unregisterWindowActor('Prompt');
  ChromeUtils.registerWindowActor('Prompt', {
    parent: { esModuleURI: 'resource://coy/modules/Questions.sys.mjs' },
    child: {
      esModuleURI: 'resource://coy/modules/Pickers.sys.mjs',
      events: { DOMDocElementInserted: { capture: true }, pagehide: { mozSystemGroup: true } },
    },
    includeChrome: true,
    allFrames: true,
  });
  installPickers();
}
