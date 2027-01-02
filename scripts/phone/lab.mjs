#!/usr/bin/env node
// The phone lab: a phone is paired with a `coyd` that runs, over the real pairing screen, and then used. The programs are the
// ones a person has and know nothing of the lab; only the model is played. What a person would look at is read from the picture
// of the screen (the QR code), and what a person would press or type is pressed and typed.
//   1. The core opens the pairing screen, the phone reads the code from it and shows six digits. Others get it nowhere, its own let it in.
//   2. A task starts from the phone, and its answer grows there and is whole.
//   3. A command waits for leave. The phone gives it, and the command runs once. With the app the message that asks for it has a picture,
//      pasted from the phone's clipboard, and the model gets that. Then a page that a program on the PC serves to itself alone opens on
//      the phone, with a line to its server that stays. The app gets there by its address in an answer.
//   4. The core stops and starts again, with a file on its way in each direction: the phone finds it, has the conversation, and both files
//      arrive whole. The app has one shared by another app of the phone, is asked about one on mobile data, and says something about them.
//      Then the agent sends one with its own tool, and the conversation has a card for it.
//      With `--installed` (Windows) the core comes back as the next version, from another folder. The firewall was asked once, and nothing
//      is asked again.
//   5. The PC throws the phone out: it is out at once and does not get in again.
//   6. The app renews itself: one press, Android's leave, and a download that breaks off. The newer one has what the older one had.
//   7. The core is killed while the pairing screen is up: the person has their own desktop back. `--kills` does it that many times.
// The phone is the software phone, or the app in an Android emulator, which loses the network and is thrown out of the memory on
// the way too.
// Usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --evidence <folder> [--kills <times>]
//          [--installed] (--phone <coy-soft-phone> | --app <apk> --operator <apk> --device <virtual device> [--older <apk> --newer <apk>])
//   The older and the newer app are debug builds, which take the lab's list of releases, with their versions in their names.
//   The emulator is the one of the SDK in ANDROID_HOME. The PC's screen is read by lib/read-screen.py with the Python of
//   COY_LAB_PYTHON. Linux needs Xvfb, openbox, xdotool and ImageMagick besides, Windows PowerShell 7.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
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
import { basename, join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { stageExecutable, startCore } from '../rust-core/lib/core-session.mjs';
import { AppPhone } from './lib/app-phone.mjs';
import { Installed } from './lib/installed.mjs';
import { pcScreen } from './lib/pc-screen.mjs';
import { playReleases } from './lib/releases.mjs';
import { SoftPhone } from './lib/soft-phone.mjs';
import { HANG_MS, until } from './lib/until.mjs';

const MODEL = 'scripted';
const COUNT = '하나부터 여섯까지 세어 주세요';
const BUILD = '빈 파일을 하나 만들어 주세요';
const SEND = '결과 파일을 휴대폰으로 보내 주세요';
const PAGE = '미리 볼 주소를 알려 주세요';
const FIRST_HALF = '하나, 둘, 셋, ';
const SECOND_HALF = '넷, 다섯, 여섯.';
const BUILT = '파일을 **만들었습니다**.';
const SENT = '파일을 **보냈습니다**.';

const say = (text) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${text}`);

/**
 * The model. A reply to COUNT stops in its middle until `go()`; BUILD calls the shell, and SEND the tool that sends files to the phone. Who asks
 * for the PAGE gets `address`.
 */
async function playModel(address) {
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
    const use = (name, args) => {
      const call = { name, arguments: JSON.stringify(args) };
      event({ role: 'assistant', tool_calls: [{ index: 0, id: `call_${name}`, type: 'function', function: call }] });
      return end('tool_calls');
    };
    if (last.includes(COUNT)) {
      speak(FIRST_HALF);
      await held;
      speak(SECOND_HALF);
    } else if (last.includes(BUILD) && !answersTool) return use('shell', { command: 'echo made >> made.txt' });
    else if (last.includes(SEND) && !answersTool) return use('send_to_phone', { paths: ['result.txt'] });
    else speak(last.includes(PAGE) ? address : last.includes(SEND) ? SENT : BUILT);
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

/**
 * What a person builds and wants to see: a page that only this computer can reach. Its title comes over a WebSocket of another port, as the
 * pages of development servers hear of changes.
 */
async function playPage() {
  const title = '서버가 보낸 제목';
  const lines = [];
  const line = createHttpServer().on('upgrade', (request, socket) => {
    const proof = createHash('sha1').update(
      `${request.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`
    );
    const words = Buffer.from(title);
    lines.push(socket.on('error', () => {}));
    socket.write(
      `HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: ${proof.digest('base64')}\r\n\r\n`
    );
    socket.write(Buffer.concat([Buffer.from([0x81, words.length]), words]));
  });
  const page = createHttpServer((_, response) => {
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    response.end(`<!doctype html><meta name="viewport" content="width=device-width"><title>…</title><h1>…</h1><script>
      new WebSocket('ws://localhost:${line.address().port}/').onmessage = ({ data }) => {
        document.title = document.querySelector('h1').textContent = data;
      };</script>`);
  });
  for (const server of [line, page]) {
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
  }
  const close = () => {
    for (const socket of lines) socket.destroy();
    for (const server of [line, page]) {
      server.closeAllConnections();
      server.close();
    }
  };
  return { address: `http://localhost:${page.address().port}/`, title, close };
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

/** A file of 128 MB. Each megabyte differs from the others in its first bytes, so that a piece in the wrong place shows. */
function film(root, name) {
  const block = randomBytes(1 << 20);
  const file = openSync(join(root, name), 'w');
  for (let at = 0; at < 128; at += 1) {
    block.writeUInt32BE(at, 0);
    writeSync(file, block);
  }
  closeSync(file);
  return join(root, name);
}

const same = (one, other) => assert.ok(readFileSync(one).equals(readFileSync(other)), `${other} is ${one}`);

/** Pauses the only file that goes `way` in its middle, from the computer. Answers its id, and nothing when it was faster than the lab. */
async function holdInTheMiddle(core, way) {
  for (const end = Date.now() + HANG_MS; Date.now() < end; ) {
    const transfer = (await core.call('files/list', {})).transfers.find((one) => one.way === way);
    if (transfer?.state === 'done') {
      say(`   ${transfer.name} was there before it could be held`);
      return undefined;
    }
    if (transfer?.state !== 'moving' || transfer.held === 0) continue;
    if ((await core.call('files/pause', { id: transfer.id })).transfer.state === 'paused') return transfer.id;
  }
  throw new Error(`no file moved ${way}`);
}

/** The next core has what was held where the last one left it. */
async function isStillHeld(core, held) {
  const { transfers } = await core.call('files/list', {});
  const { state, name, held: bytes, size } = transfers.find((transfer) => transfer.id === held);
  assert.equal(state, 'paused', `${name} in the next core`);
  assert.ok(bytes > 0 && bytes < size, `${name} has ${bytes} of ${size}`);
  say(`   ${name} goes on at ${Math.round((100 * bytes) / size)} %`);
}

const allDone = (core, count) =>
  until(`the end of all ${count} files in the core`, async () => {
    const { transfers } = await core.call('files/list', {});
    return transfers.length === count && transfers.every((transfer) => transfer.state === 'done');
  });

/** A file from the phone into the folder of its session, and then one to the phone. Each is paused in its middle and its program on the
 *  phone ended, so that both ends start again with it under way. `goOn` finishes them with the core that came after. One after the other:
 *  a phone has one conversation, and two programs with its key would take it from each other. */
async function holdOneEachWay({ core, phone, folder, root }) {
  const [up, down, received] = [film(root, 'recording.wav'), film(root, 'build.apk'), join(root, 'received')];
  const hold = async (way, program) => {
    const id = await holdInTheMiddle(core, way).catch((error) => {
      throw new Error(`${error.message}\n${program.said.stderr}`);
    });
    if (id) program.stop();
    const code = await program.end();
    if (!id) assert.equal(code, 0, program.said.stderr);
    return id;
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
      same(join(root, 'note.txt'), join(folder, 'note.txt'));
      for (const [held, way] of [
        [sent, 'toComputer'],
        [taken, 'toPhone'],
      ]) {
        if (!held) continue;
        await isStillHeld(next, held);
        await phone.files.resume(held);
        const program = way === 'toPhone' ? phone.files.receive(received) : phone.files.send(up, held);
        assert.equal(await program.end(), 0, program.said.stderr);
        assert.match(program.said.stdout, new RegExp(`^done\t${held}\t`, 'm'));
      }
      same(up, join(folder, 'recording.wav'));
      same(down, join(received, 'build.apk'));
      await allDone(next, 3);
      say('   both files are whole on the other side, and so is one that was sent while the computer was away');
    },
  };
}

/** The same with the app, as a person has it: another app shares the first file, the second comes by itself on Wi-Fi, and both are gone on
 *  with on the page of the files. Then one more on mobile data, which asks, and a word about the first. */
async function holdWithTheApp({ core, phone, folder, root, model }) {
  const [up, down] = [film(root, 'recording.wav'), film(root, 'build.apk')];
  const [{ id }] = (await core.call('reach/read', {})).phones;
  await phone.share(up, 'audio/x-wav');
  const sent = await holdInTheMiddle(core, 'toComputer');
  await phone.launch();
  await core.call('files/send', { phone: id, path: down, note: '새 빌드입니다.' });
  const taken = await holdInTheMiddle(core, 'toPhone');
  return {
    /** The computer sleeps, the person shares something with it all the same, and the phone throws the app out of its memory. */
    async whileAway() {
      writeFileSync(join(root, 'note.txt'), 'sent to a computer that was not there');
      await phone.share(join(root, 'note.txt'), 'text/plain');
      await phone.sees(/note\.txt|파일 \d+개/, { anew: true });
    },
    async goOn(next) {
      const held = [sent, taken].filter(Boolean);
      for (const one of held) await isStillHeld(next, one);
      const names = [sent && 'recording.wav', taken && 'build.apk'].filter(Boolean);
      if (names.length === 2) await phone.goesOnWith(names);
      else for (const one of held) await next.call('files/resume', { id: one });
      await allDone(next, 3);
      same(join(root, 'note.txt'), join(folder, 'note.txt'));
      same(up, join(folder, 'recording.wav'));
      const received = mkdtempSync(join(root, 'received-'));
      same(down, await phone.landed('build.apk', received));
      say('   both files are whole on the other side, and so is one that was shared while the computer was away');

      await phone.leavesWifi();
      const plan = join(root, 'plan.txt');
      writeFileSync(plan, 'small, and asked about all the same');
      await next.call('files/send', { phone: id, path: plan });
      await phone.takesOverMobileData('plan.txt');
      await allDone(next, 4);
      same(plan, await phone.landed('plan.txt', received));
      await phone.backOnWifi();
      say('   on mobile data the phone asked first');

      await phone.saysOfFiles(['recording.wav', 'note.txt'], '이 녹음을 글로 옮겨 주세요', BUILT);
      await until('the word about the files', () => model.asked.length === 5);
      assert.match(model.asked.at(-1).last, /\.\/recording\.wav.*\.\/note\.txt/, 'the agent hears where the files lie');
      say('   and a message spoke of the files where they lie');

      const result = join(folder, 'result.txt');
      writeFileSync(result, 'sent by the agent itself');
      await phone.getsFromAgent(SEND, 'result.txt', SENT);
      await allDone(next, 5);
      same(result, await phone.landed('result.txt', received));
      say('   the agent sent one by itself, and its card leads to it');
    },
  };
}

async function lab(options) {
  const evidence = resolve(options.evidence);
  mkdirSync(evidence, { recursive: true });
  // Windows names the folder of a runner by its short name, `RUNNER~1`, and the core tells of folders by their long ones.
  const root = realpathSync.native(mkdtempSync(join(tmpdir(), 'coy-phone-lab-')));
  const page = await playPage();
  const model = await playModel(page.address);
  const screen = await pcScreen(evidence).open();
  const phone = phoneOf(options, evidence, root);
  const installed = options.installed && Installed.of(realpathSync(options.bundle));
  const staged = installed ? undefined : bundleOf(options, root);
  let core;
  let failure;
  // The core starts the pairing screen itself, so it has to know the display.
  const start = (home = root) =>
    startCore({
      staged: installed ? join(installed.core, 'coyd') : staged,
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
    // Nobody tells the core of it: the phone finds it, and what a person works in is a project from then on.
    const folder = join(root, 'home', 'project');
    mkdirSync(folder, { recursive: true });
    const projects = async () => (await core.call('project/list', {})).projects.map((project) => project.path);
    const reach = () => core.call('reach/read', {});

    say('1. pairing');
    assert.equal((await reach()).listener.state, 'off', 'nobody can reach a core whose owner has not asked for it');
    const port = await freePort();
    await core.call('reach/write', { port });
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
    // No key counts in the first moment here either.
    await delay(1000);
    await screen.picture('digits');
    // A slip of the fingers first: the last digit is another.
    const type = (digits) => screen.press(...digits, 'Return');
    await type(onPhone.slice(0, -1) + ((Number(onPhone.at(-1)) + 1) % 10));
    await delay(1000);
    await screen.picture('other-digits');
    assert.deepEqual((await reach()).phones, [], 'other digits let nobody in');
    await type(onPhone);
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
    say(`   paired as ${state.phones[0].name} with ${onPhone}, typed at the PC`);
    if (installed) {
      await installed.allow(core);
      await installed.listens(core, port);
      say(`   the person has allowed ${installed.program}`);
    }

    say('2. a task from the phone, in a folder that it finds by itself');
    assert.deepEqual(await projects(), []);
    say(`   ${await phone.finds(folder)}`);
    assert.deepEqual(
      (await projects()).map((path) => realpathSync(path)),
      [realpathSync(folder)]
    );
    await phone.start(folder, COUNT, FIRST_HALF);
    await phone.meanwhile(() => model.go());
    await phone.answered(FIRST_HALF + SECOND_HALF);

    say('3. leave from the phone');
    await phone.sayAndAllow(BUILD, BUILT, before);
    assert.equal(readFileSync(join(folder, 'made.txt'), 'utf8').trim(), 'made', 'the command ran once');
    if (!phone.files) {
      const { last } = model.asked.find((one) => one.last.includes(BUILD));
      assert.match(last, /data:image\//, 'the model sees the picture that was pasted into the message');
      say('   and the picture in the message reached the model');
    }
    await phone.opensPage(PAGE, page);
    say(`   and ${page.address} opened on the phone`);

    say('4. the core stops and starts again');
    const hold = phone.files ? holdOneEachWay : holdWithTheApp;
    const files = await hold({ core, phone, folder, root, model });
    // As the desktop app does it. The app is still connected.
    await core.stop({ reason: 'userStop' });
    await files.whileAway();
    await installed?.update();
    core = await start();
    await files.goOn(core);
    if (installed) {
      await installed.listens(core, port);
      say(
        `   the core came back as ${installed.version}, and phones may still come in: ${JSON.stringify(installed.rules())}`
      );
    }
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
    // Twice for a step that calls a tool.
    assert.equal(model.asked.length, phone.files ? 3 : 7, 'the model was asked once for each step');

    if (options.newer && !unheard) {
      say('6. the app renews itself');
      const [from, to] = [options.older, options.newer].map((file) => /\d+\.\d+\.\d+/.exec(basename(file))[0]);
      const releases = await playReleases(resolve(options.newer), to);
      try {
        const questions = await phone.renews({ older: resolve(options.older), releases, core, to });
        const [whole, rest] = releases.asked;
        assert.deepEqual([releases.asked.length, whole], [2, undefined], 'it was downloaded once');
        assert.match(rest, /^bytes=[1-9]\d*-$/, 'and went on where it had stopped');
        say(`   ${from} became ${to}, and Android asked ${questions} times before that`);
      } finally {
        releases.close();
      }
    }

    say('7. the core is killed under the pairing screen');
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
    page.close();
    await phone.close();
    await screen.close();
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const names = [
    'bundle',
    'coyd',
    'desktop',
    'phone',
    'app',
    'operator',
    'device',
    'older',
    'newer',
    'evidence',
    'kills',
  ];
  const texts = Object.fromEntries(names.map((name) => [name, { type: 'string' }]));
  const { values } = parseArgs({ options: { ...texts, installed: { type: 'boolean' } } });
  const all = (...wanted) => wanted.every((name) => values[name]);
  if (
    !all('evidence') ||
    !(all('bundle') || all('coyd', 'desktop')) ||
    !(all('phone') || all('app', 'operator', 'device')) ||
    Boolean(values.older) !== Boolean(values.newer) ||
    (values.installed && !values.bundle)
  ) {
    console.error(
      'usage: node scripts/phone/lab.mjs (--bundle <folder> | --coyd <program> --desktop <coy-desktop>) --evidence <folder> [--kills <times>] [--installed] (--phone <coy-soft-phone> | --app <apk> --operator <apk> --device <virtual device> [--older <apk> --newer <apk>])'
    );
    process.exit(2);
  }
  await lab(values);
  say('the phone was paired over the real screen, worked, found the core again, and was thrown out');
}
