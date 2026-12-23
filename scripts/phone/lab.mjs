#!/usr/bin/env node
// The phone lab: a phone is paired with a `coyd` that runs, over the real pairing screen, and then used. The programs are the
// ones a person has and know nothing of the lab; only the model is played. What a person would look at is read from the picture
// of the screen (the QR code, the six digits), and what a person would press is pressed.
//   1. The core opens the pairing screen, the phone reads the code from it, both show the same digits, and the phone is in.
//   2. A task starts from the phone, and its answer grows there and is whole.
//   3. A command waits for leave. The phone gives it, and the command runs once.
//   4. The core stops and starts again: the phone finds it and has the conversation.
//   5. The PC throws the phone out: it is out at once and does not get in again.
// Usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --phone <coy-soft-phone>
//          --evidence <folder>
//   Linux needs Xvfb, openbox, xdotool, ImageMagick, zbarimg and tesseract; Windows PowerShell 7, tesseract, and Python with
//   zxing-cpp and Pillow.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import {
  copyFileSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { stageExecutable, startCore, within } from '../rust-core/lib/core-session.mjs';
import { pcScreen } from './lib/pc-screen.mjs';

/** Something that has not come by now hangs: it fails with a message instead of waiting. */
const HANG_MS = 60_000;
const MODEL = 'scripted';
const COUNT = '하나부터 여섯까지 세어 주세요';
const BUILD = '빈 파일을 하나 만들어 주세요';
const FIRST_HALF = '하나, 둘, 셋, ';
const SECOND_HALF = '넷, 다섯, 여섯.';

const say = (text) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${text}`);

/** Reads until something is there. */
async function until(what, read, ms = HANG_MS) {
  for (const end = Date.now() + ms; Date.now() < end; await delay(100)) {
    const found = await read();
    if (found) return found;
  }
  throw new Error(`${what} did not come within ${ms / 1000} s`);
}

/** The model. A reply to COUNT stops in its middle until `go()`; BUILD calls the shell. */
async function playModel() {
  let go;
  const held = new Promise((done) => (go = done));
  const asked = [];
  const server = createHttpServer(async (request, response) => {
    let body = '';
    for await (const part of request) body += part;
    if (request.method !== 'POST') {
      response.writeHead(200, { 'content-type': 'application/json' });
      return response.end(JSON.stringify({ object: 'list', data: [{ id: MODEL, object: 'model' }] }));
    }
    const { messages, tools } = JSON.parse(body);
    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const event = (delta, finish_reason = null) =>
      response.write(`data: ${JSON.stringify({ model: MODEL, choices: [{ index: 0, delta, finish_reason }] })}\n\n`);
    const speak = (content) => event({ role: 'assistant', content });
    const end = (reason) => {
      event({}, reason);
      response.end('data: [DONE]\n\n');
    };
    if (!tools?.length) {
      speak('숫자 세기');
      return end('stop');
    }
    const last = JSON.stringify(messages.filter(({ role }) => role === 'user').at(-1));
    const answersTool = messages.at(-1).role === 'tool';
    asked.push({ last, answersTool });
    if (last.includes(COUNT)) {
      speak(FIRST_HALF);
      await held;
      speak(SECOND_HALF);
    } else if (last.includes(BUILD) && !answersTool) {
      const call = { name: 'shell', arguments: JSON.stringify({ command: 'echo made >> made.txt' }) };
      event({ role: 'assistant', tool_calls: [{ index: 0, id: 'call_1', type: 'function', function: call }] });
      return end('tool_calls');
    } else speak('파일을 **만들었습니다**.');
    end('stop');
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const close = () => {
    server.closeAllConnections();
    server.close();
  };
  return { baseURL: `http://127.0.0.1:${server.address().port}`, asked, go, close };
}

/** A hook that has the person asked before every command: the plain calls of a task ask nobody otherwise. */
function askBeforeCommands({ dataDir }) {
  const decision = {
    hookEventName: 'PreToolUse',
    permissionDecision: 'ask',
    permissionDecisionReason: '파일을 만드는 명령입니다.',
  };
  const command = `echo '${JSON.stringify({ hookSpecificOutput: decision })}'`;
  const hooks = { PreToolUse: [{ matcher: '*', hooks: [{ type: 'command', command, shell: 'bash', timeout: 60 }] }] };
  writeFileSync(join(dataDir, 'hooks.json'), JSON.stringify({ hooks }));
}

/** A port that nobody has now. */
async function freePort() {
  const server = createServer().listen(0, '0.0.0.0');
  await once(server, 'listening');
  const { port } = server.address();
  server.close();
  await once(server, 'close');
  return port;
}

/** The software phone: the phone's core in a console. */
class SoftPhone {
  constructor(program, folder) {
    this.program = program;
    this.store = join(folder, 'phone');
    mkdirSync(this.store);
  }

  run(...args) {
    const child = spawn(this.program, ['--store', this.store, ...args], { stdio: 'pipe' });
    const said = { stdout: '', stderr: '' };
    for (const stream of ['stdout', 'stderr'])
      child[stream].setEncoding('utf8').on('data', (text) => (said[stream] += text));
    const closed = once(child, 'close').then(([code]) => code);
    const hears = (stream, text) =>
      until(`"${text}" on the phone's ${stream}`, () => said[stream].includes(text)).catch((error) => {
        child.kill();
        throw new Error(`${error.message}\nstdout:\n${said.stdout}\nstderr:\n${said.stderr}`);
      });
    const end = () => within(closed, HANG_MS, `the phone's ${args.join(' ')}`).finally(() => child.kill());
    return { said, hears, end, type: (line) => child.stdin.write(`${line}\n`), stop: () => child.kill() };
  }

  async pair(code) {
    this.pairing = this.run('--name', '실험실 휴대폰', 'pair', code);
    const { said } = this.pairing;
    return until('the digits on the phone', () => /^\d{6}$/m.exec(said.stdout)?.[0]);
  }

  async paired() {
    assert.equal(await this.pairing.end(), 0, this.pairing.said.stderr);
    const [host] = execFileSync(this.program, ['--store', this.store, 'hosts']).toString().trim().split('\t');
    this.host = ['--host', host];
  }

  /** Starts a task and answers its session once the first half of the answer is there. */
  async start(folder, text, first) {
    this.task = this.run(...this.host, 'new', folder, text);
    await this.task.hears('stdout', first);
    return /^session (\S+)$/m.exec(this.task.said.stderr)[1];
  }

  /** The rest of the task's answer, after whatever happened meanwhile. */
  async finished() {
    assert.equal(await this.task.end(), 0, this.task.said.stderr);
    return this.task.said.stdout;
  }

  /** Says something that needs leave, and gives it. */
  async sayAndAllow(session, text) {
    const turn = this.run(...this.host, 'say', session, text);
    await turn.hears('stderr', 'or deny?');
    turn.type('allow');
    assert.equal(await turn.end(), 0, turn.said.stderr);
    return turn.said.stdout;
  }

  async read(session) {
    const reading = this.run(...this.host, 'show', session);
    assert.equal(await reading.end(), 0, reading.said.stderr);
    return reading.said.stdout;
  }

  /** Asks for the sessions and answers why the PC does not let it in. */
  async refused() {
    const trying = this.run(...this.host, 'list');
    const why = await until('the refusal on the phone', () => /^closed: .*$/m.exec(trying.said.stderr)?.[0]);
    trying.stop();
    return why;
  }
}

/** The bundle that a person unpacks: the desktop app, and the core in a folder beside it. */
function bundleOf({ bundle, coyd, desktop }, root) {
  if (bundle) return join(resolve(bundle), 'core', 'coyd');
  const folder = join(root, 'bundle');
  mkdirSync(folder);
  const app = join(folder, 'coy-desktop');
  try {
    linkSync(resolve(desktop), app);
  } catch {
    copyFileSync(resolve(desktop), app);
  }
  return stageExecutable(join(folder, 'core'), resolve(coyd));
}

async function lab(options) {
  const evidence = resolve(options.evidence);
  mkdirSync(evidence, { recursive: true });
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'coy-phone-lab-')));
  const model = await playModel();
  const screen = await pcScreen(evidence).open();
  const phone = new SoftPhone(resolve(options.phone), root);
  const staged = bundleOf(options, root);
  let core;
  let failure;
  // The core starts the pairing screen itself, so it has to know the display.
  const start = () =>
    startCore({
      staged,
      root,
      prepare: askBeforeCommands,
      readyTimeoutMs: HANG_MS,
      extraEnv: screen.programs,
      clientName: 'lab',
    });
  try {
    core = await start();
    const { id: provider } = await core.call('account/saveCustomProvider', {
      input: { schemaVersion: 2, name: 'Scripted', protocol: 'openai-chat', baseURL: model.baseURL, auth: 'none' },
    });
    await core.call('config/completeOnboarding', { payload: {} });
    await core.call('route/set', { route: { provider, model: MODEL, keepMainModel: false } });
    const folder = join(root, 'project');
    mkdirSync(folder);
    const reach = () => core.call('reach/read', {});

    say('1. pairing');
    assert.equal((await reach()).listener.state, 'off', 'nobody can reach a core whose owner has not asked for it');
    await core.call('reach/write', { port: await freePort() });
    await core.call('reach/pairing/start', { look: { theme: 'dark', locale: 'ko', reducedMotion: true } });
    // The card has to be on the screen before the key is pressed, and it takes no key in its first moment.
    await delay(4000);
    const [own, stage] = [
      process.platform === 'win32' ? 'a desktop of its own' : 'the desktop',
      await screen.desktop(),
    ];
    say(`   the pairing screen is on ${own} (${stage})`);
    if (process.platform === 'win32') assert.notEqual(stage, 'Default', 'it is apart from every other program');
    await screen.picture('announced');
    await screen.press('Return');
    const code = await until('the code on the screen', async () => screen.code(await screen.picture('code')));
    const onPhone = await phone.pair(code);
    const onScreen = await until('the digits on the screen', async () => screen.digits(await screen.picture('digits')));
    assert.equal(onScreen, onPhone, 'the PC shows the digits of the phone');
    // The buttons take no key in the first moment here either.
    await delay(1000);
    // Nothing has the focus at this step: the person goes to "They match" with the keys and presses it.
    await screen.press('Tab', 'Tab', 'Tab', 'Return');
    await phone.paired();
    await delay(1000);
    await screen.picture('paired');
    await screen.press('Return');
    await until('the way back to the own desktop', async () => (await screen.desktop()) === 'Default');
    const state = await until('the phone in the list', async () => {
      const now = await reach();
      return now.phones.length && now;
    });
    assert.deepEqual([state.enabled, state.phones.length, state.phones[0].name], [true, 1, '실험실 휴대폰']);
    say(`   paired as ${state.phones[0].name}, both with ${onPhone}`);

    say('2. a task from the phone');
    const session = await phone.start(folder, COUNT, FIRST_HALF);
    model.go();
    const counted = await phone.finished();
    assert.equal(counted, `> ${COUNT}\n${FIRST_HALF}${SECOND_HALF}\n- done\n`);

    say('3. leave from the phone');
    const built = await phone.sayAndAllow(session, BUILD);
    assert.match(built, /파일을 \*\*만들었습니다\*\*\.\n- done\n$/);
    assert.equal(readFileSync(join(folder, 'made.txt'), 'utf8').trim(), 'made', 'the command ran once');

    say('4. the core stops and starts again');
    await core.stop();
    core = await start();
    assert.equal(await phone.read(session), counted + built, 'the conversation is whole');

    say('5. the phone is thrown out');
    const [{ id }] = (await reach()).phones;
    const removed = await core.call('reach/phone/remove', { id });
    assert.deepEqual(removed.phones, []);
    say(`   ${await phone.refused()}`);
    assert.equal(model.asked.length, 3, 'the model was asked once for each step');
  } catch (error) {
    failure = error;
    // The screen may be what failed.
    await screen.picture('failed').catch(() => {});
    if (core) writeFileSync(join(evidence, 'core.txt'), core.tail());
    throw error;
  } finally {
    // A core that does not stop is a failure of its own, unless it only follows from the first one.
    await core?.stop().catch((error) => {
      if (!failure) throw error;
    });
    model.close();
    await screen.close();
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: Object.fromEntries(
      ['bundle', 'coyd', 'desktop', 'phone', 'evidence'].map((name) => [name, { type: 'string' }])
    ),
  });
  if (!(values.bundle || (values.coyd && values.desktop)) || !values.phone || !values.evidence) {
    console.error(
      'usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --phone <coy-soft-phone> --evidence <folder>'
    );
    process.exit(2);
  }
  await lab(values);
  say('the phone was paired over the real screen, worked, found the core again, and was thrown out');
}
