#!/usr/bin/env node
// The phone lab: a phone is paired with a `coyd` that runs, over the real pairing screen, and then used. The programs are the
// ones a person has and know nothing of the lab; only the model is played. What a person would look at is read from the picture
// of the screen (the QR code, the six digits), and what a person would press is pressed.
//   1. The core opens the pairing screen, the phone reads the code from it, both show the same digits, and the phone is in.
//   2. A task starts from the phone, and its answer grows there and is whole.
//   3. A command waits for leave. The phone gives it, and the command runs once.
//   4. The core stops and starts again, with a file on its way in each direction where the phone knows files: the phone finds it, has
//      the conversation, and both files arrive whole.
//   5. The PC throws the phone out: it is out at once and does not get in again.
//   6. The core is killed while the pairing screen is up: the person has their own desktop back. `--kills` does it that many times.
// The phone is the software phone, or the app in an Android emulator, which loses the network and is thrown out of the memory on
// the way too.
// Usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --evidence <folder> [--kills <times>]
//          (--phone <coy-soft-phone> | --app <apk> --operator <apk> --device <virtual device>)
//   The emulator is the one of the SDK in ANDROID_HOME. The PC's screen is read by lib/read-screen.py with the Python of
//   COY_LAB_PYTHON. Linux needs Xvfb, openbox, xdotool and ImageMagick besides, Windows PowerShell 7.
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import {
  closeSync,
  copyFileSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { stageExecutable, startCore } from '../rust-core/lib/core-session.mjs';
import { AppPhone } from './lib/app-phone.mjs';
import { pcScreen } from './lib/pc-screen.mjs';
import { SoftPhone } from './lib/soft-phone.mjs';
import { HANG_MS, until } from './lib/until.mjs';

const MODEL = 'scripted';
const COUNT = '하나부터 여섯까지 세어 주세요';
const BUILD = '빈 파일을 하나 만들어 주세요';
const FIRST_HALF = '하나, 둘, 셋, ';
const SECOND_HALF = '넷, 다섯, 여섯.';
const BUILT = '파일을 **만들었습니다**.';

const say = (text) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${text}`);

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
    } else speak(BUILT);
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

const phoneOf = ({ phone, app, operator, device }, evidence, folder) =>
  phone
    ? new SoftPhone(resolve(phone), folder)
    : new AppPhone({
        sdk: process.env.ANDROID_HOME,
        app: resolve(app),
        operator: resolve(operator),
        device,
        evidence,
        folder,
      });

/** Kills the core under its pairing screen, `times` times, each time but the first another core. */
export async function killCores({ first, start, screen, before, times }) {
  let core = first;
  try {
    for (let left = times; left > 0; left -= 1) {
      if (!core) {
        core = await start();
        await core.call('config/completeOnboarding', { payload: {} });
      }
      await core.call('reach/pairing/start', { look: { theme: 'light', locale: 'ko', reducedMotion: true } });
      await until('the pairing screen', () => screen.covered());
      await delay(1000);
      await screen.picture('before-the-kill');
      const { client, discovery } = core;
      process.kill(discovery.pid, 'SIGKILL');
      core = undefined;
      await client.close();
      // Left to Windows alone, this showed a black screen in 4 of 33 kills (December 2026).
      await screen.back(`the own desktop after the core was killed, with ${left - 1} to go`, before, 15_000);
    }
  } finally {
    if (core) process.kill(core.discovery.pid, 'SIGKILL');
  }
}

/** A file from the phone into the folder of its session, and then one to the phone. Each is paused in its middle and its program on the
 *  phone ended, so that both ends start again with it under way. `goOn` finishes them with the core that came after. One after the other:
 *  a phone has one conversation, and two programs with its key would take it from each other. */
async function holdOneEachWay({ core, phone, folder, root }) {
  const write = (name) => {
    const block = randomBytes(1 << 20);
    const file = openSync(join(root, name), 'w');
    // Each megabyte differs from the others in its first bytes, so that a piece in the wrong place shows.
    for (let at = 0; at < 128; at += 1) {
      block.writeUInt32BE(at, 0);
      writeSync(file, block);
    }
    closeSync(file);
    return join(root, name);
  };
  const [up, down, received] = [write('recording.wav'), write('build.apk'), join(root, 'received')];
  const only = async (way) => (await core.call('files/list', {})).transfers.find((transfer) => transfer.way === way);
  /** Answers the id once it is paused, and nothing when the computer was faster than the lab. */
  const hold = async (way, program) => {
    for (const end = Date.now() + HANG_MS; Date.now() < end; ) {
      const transfer = await only(way);
      if (transfer?.state === 'done') {
        assert.equal(await program.end(), 0, program.said.stderr);
        say(`   ${transfer.name} was there before it could be held`);
        return undefined;
      }
      if (transfer?.state !== 'moving' || transfer.held === 0) continue;
      if ((await core.call('files/pause', { id: transfer.id })).transfer.state !== 'paused') continue;
      program.stop();
      await program.end();
      return transfer.id;
    }
    throw new Error(`no file moved ${way}\n${program.said.stderr}`);
  };
  const [{ id }] = (await core.call('reach/read', {})).phones;
  const sent = await hold('toComputer', phone.files.send(up));
  await core.call('files/send', { phone: id, path: down, note: 'the build' });
  const taken = await hold('toPhone', phone.files.receive(received));
  let kept;
  return {
    /** The computer sleeps, and the person sends something to it all the same. */
    async whileAway() {
      writeFileSync(join(root, 'note.txt'), 'sent to a computer that was not there');
      kept = phone.files.send(join(root, 'note.txt'));
      await kept.hears('stderr', 'unheard ');
    },
    async goOn(next) {
      assert.equal(await kept.end(), 0, kept.said.stderr);
      assert.equal(readFileSync(join(folder, 'note.txt'), 'utf8'), 'sent to a computer that was not there');
      for (const [held, way] of [
        [sent, 'toComputer'],
        [taken, 'toPhone'],
      ]) {
        if (!held) continue;
        const { transfers } = await next.call('files/list', {});
        const { state, name, held: bytes, size } = transfers.find((transfer) => transfer.id === held);
        assert.equal(state, 'paused', `${name} in the next core`);
        assert.ok(bytes > 0 && bytes < size, `${name} has ${bytes} of ${size}`);
        say(`   ${name} goes on at ${Math.round((100 * bytes) / size)} %`);
        await phone.files.resume(held);
        const program = way === 'toPhone' ? phone.files.receive(received) : phone.files.send(up, held);
        assert.equal(await program.end(), 0, program.said.stderr);
        assert.match(program.said.stdout, new RegExp(`^done\t${held}\t`, 'm'));
      }
      const same = (one, other) => assert.ok(readFileSync(one).equals(readFileSync(other)), `${other} is ${one}`);
      same(up, join(folder, 'recording.wav'));
      same(down, join(received, 'build.apk'));
      await until('the end of every file in the core', async () => {
        const { transfers } = await next.call('files/list', {});
        return transfers.length === 3 && transfers.every((transfer) => transfer.state === 'done');
      });
      say('   both files are whole on the other side, and so is one that was sent while the computer was away');
    },
  };
}

async function lab(options) {
  const evidence = resolve(options.evidence);
  mkdirSync(evidence, { recursive: true });
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'coy-phone-lab-')));
  const model = await playModel();
  const screen = await pcScreen(evidence).open();
  const phone = phoneOf(options, evidence, root);
  const staged = bundleOf(options, root);
  let core;
  let failure;
  // The core starts the pairing screen itself, so it has to know the display.
  const start = (home = root) =>
    startCore({
      staged,
      root: home,
      prepare: askBeforeCommands,
      readyTimeoutMs: HANG_MS,
      extraEnv: screen.programs,
      clientName: 'lab',
    });
  try {
    const before = await screen.picture('before');
    await phone.open({ before });
    core = await start();
    const { id: provider } = await core.call('account/saveCustomProvider', {
      input: { schemaVersion: 2, name: 'Scripted', protocol: 'openai-chat', baseURL: model.baseURL, auth: 'none' },
    });
    await core.call('config/completeOnboarding', { payload: {} });
    await core.call('route/set', { route: { provider, model: MODEL, keepMainModel: false } });
    const folder = join(root, 'project');
    mkdirSync(folder);
    await core.call('project/create', { path: folder });
    const reach = () => core.call('reach/read', {});

    say('1. pairing');
    assert.equal((await reach()).listener.state, 'off', 'nobody can reach a core whose owner has not asked for it');
    await core.call('reach/write', { port: await freePort() });
    await core.call('reach/pairing/start', { look: { theme: 'dark', locale: 'ko', reducedMotion: true } });
    say(`   the pairing screen is up (${await until('the pairing screen', () => screen.covered())})`);
    // The card takes no key in its first moment.
    await delay(2000);
    await screen.picture('announced');
    await screen.press('Return');
    const seen = await until('the code on the screen', async () => {
      const picture = await screen.picture('code');
      const code = screen.code(picture);
      return code && { code, picture: screen.square(picture) };
    });
    const onPhone = await phone.pair(seen);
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
    await screen.back('the way back to the own desktop', before, 15_000);
    const state = await until('the phone in the list', async () => {
      const now = await reach();
      return now.phones.length && now;
    });
    assert.deepEqual([state.enabled, state.phones.length, state.phones[0].name], [true, 1, phone.name]);
    say(`   paired as ${state.phones[0].name}, both with ${onPhone}`);

    say('2. a task from the phone');
    await phone.start(folder, COUNT, FIRST_HALF);
    await phone.meanwhile(() => model.go());
    await phone.answered(FIRST_HALF + SECOND_HALF);

    say('3. leave from the phone');
    await phone.sayAndAllow(BUILD, BUILT);
    assert.equal(readFileSync(join(folder, 'made.txt'), 'utf8').trim(), 'made', 'the command ran once');

    say('4. the core stops and starts again');
    const files = phone.files && (await holdOneEachWay({ core, phone, folder, root }));
    // As the desktop app does it. The app is still connected.
    await core.stop({ reason: 'userStop' });
    await files?.whileAway();
    core = await start();
    await files?.goOn(core);
    await phone.readsAll();

    say('5. the phone is thrown out');
    const [{ id }] = (await reach()).phones;
    const removed = await core.call('reach/phone/remove', { id });
    assert.deepEqual(removed.phones, []);
    // The last step has nothing to do with the phone, and a lab on Windows takes an hour to come this far.
    let unheard;
    await phone.refused().then(
      (why) => say(`   ${why}`),
      (error) => {
        unheard = error;
        say(`   ${error.message}`);
      }
    );
    assert.equal(model.asked.length, 3, 'the model was asked once for each step');

    say('6. the core is killed under the pairing screen');
    const first = core;
    core = undefined;
    // A folder of its own for each: the one that was killed leaves word of itself in its own.
    const another = () => start(mkdtempSync(join(root, 'killed-')));
    await killCores({ first, start: another, screen, before, times: Number(options.kills ?? 1) });
    if (unheard) throw unheard;
  } catch (error) {
    failure = error;
    // The screen may be what failed.
    await Promise.allSettled([screen.picture('failed'), phone.picture('failed')]);
    if (core) writeFileSync(join(evidence, 'core.txt'), core.tail());
    throw error;
  } finally {
    // A core that does not stop is a failure of its own, unless it only follows from the first one.
    await core?.stop({ reason: 'userStop' }).catch((error) => {
      if (!failure) throw error;
    });
    model.close();
    await phone.close();
    await screen.close();
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const names = ['bundle', 'coyd', 'desktop', 'phone', 'app', 'operator', 'device', 'evidence', 'kills'];
  const { values } = parseArgs({ options: Object.fromEntries(names.map((name) => [name, { type: 'string' }])) });
  const all = (...wanted) => wanted.every((name) => values[name]);
  if (
    !all('evidence') ||
    !(all('bundle') || all('coyd', 'desktop')) ||
    !(all('phone') || all('app', 'operator', 'device'))
  ) {
    console.error(
      'usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --evidence <folder> [--kills <times>] (--phone <coy-soft-phone> | --app <apk> --operator <apk> --device <virtual device>)'
    );
    process.exit(2);
  }
  await lab(values);
  say('the phone was paired over the real screen, worked, found the core again, and was thrown out');
}
