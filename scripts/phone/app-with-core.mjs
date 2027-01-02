#!/usr/bin/env node
// Runs the Android app's screens on this machine against a core that really runs, with a model that a script plays: starts a task, allows
// what it asks for, reads the answer and writes again (native/phone/android, RealCoreTest). There is no device in it.
// Usage: node scripts/phone/app-with-core.mjs --core <coyd> --library <folder of the host's libcoy_phone.so> [--pair] [--pictures <folder>] [-- <gradle options>]
//   --pair: over the gateway in place of the loopback port. The app reads the code that the core shows, the digits that it shows are typed, a file goes
//   each way and one comes from the agent, and at the end the core throws the phone out. The script plays the pairing screen, as the program
//   that the core starts for it.
//   The library: cargo build -p coy-phone --lib in native/phone. ANDROID_HOME as for every build of the app.
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { startCore } from '../rust-core/lib/core-session.mjs';

const APP = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', 'native', 'phone', 'android');

/** Whether the answer that the person stops has begun. */
let held = false;

/**
 * A model that sets itself steps and runs a command when it is asked to build, and leaves two of the steps undone. When it is asked to send, it
 * sends the phone two files, one of them not there. When it is asked to write, it changes a file of the project. When it is asked which files there
 * are, it names two of the project. The second side question is the one that the person stops: its first answer does not end by itself.
 */
async function model(request, response) {
  let body = '';
  for await (const part of request) body += part;
  if (request.method !== 'POST') {
    response.writeHead(200, { 'content-type': 'application/json' });
    return response.end(
      JSON.stringify({
        object: 'list',
        data: ['m', 'other'].map((id) => ({ id, object: 'model', context_length: 200_000 })),
      })
    );
  }
  const { messages, tools, model: which } = JSON.parse(body);
  response.writeHead(200, { 'content-type': 'text/event-stream' });
  const say = (delta, finish = null) =>
    response.write(
      `data: ${JSON.stringify({ model: which, choices: [{ index: 0, delta, finish_reason: finish }] })}\n\n`
    );
  const asked = JSON.stringify(messages.filter(({ role }) => role === 'user').at(-1));
  const use = (name, args) => {
    const call = { name, arguments: JSON.stringify(args) };
    say({ role: 'assistant', tool_calls: [{ index: 0, id: `c-${name}`, type: 'function', function: call }] });
    say({}, 'tool_calls');
  };
  const begins = tools?.length && messages.at(-1).role !== 'tool';
  // How many calls the turn has made so far, one with each answer.
  const made = [...messages].reverse().findIndex(({ role }) => role === 'user') / 2;
  // A side question gets a distinct streamed answer, never a tool call even when the record mentions the scripted tasks.
  if (!tools?.length && asked.includes('Side question')) {
    say({ role: 'assistant', content: 'Beside ' });
    if (!held && asked.includes('Side question 둘')) {
      held = true;
      return once(response, 'close');
    }
    await new Promise((done) => setTimeout(done, 300));
    say({ content: 'the task.' });
    say({}, 'stop');
  } else if (asked.includes('Which files')) {
    say({ role: 'assistant', content: '안내는 `docs/안내.md`에 있습니다.\n\n보고서는 `report.pdf`입니다.' });
    say({}, 'stop');
  } else if (begins && asked.includes('Build'))
    use('todo', { op: 'set', items: ['명령 실행하기', '결과 알리기', '정리하기'] });
  else if (tools?.length && made === 1 && asked.includes('Build')) use('shell', { command: 'echo made' });
  else if (tools?.length && made === 2 && asked.includes('Build')) use('todo', { op: 'advance' });
  else if (begins && asked.includes('Write'))
    use('apply_patch', {
      patch: '*** Begin Patch\n*** Update File: docs/설계 문서.md\n@@\n-# 설계\n+# 새 설계\n+새 줄\n*** End Patch',
    });
  else if (begins && asked.includes('Send'))
    use('send_to_phone', { paths: ['report.pdf', 'gone.txt'].map((name) => join(meeting, name)) });
  else {
    for (let piece = 0; piece < 60; piece++) {
      say({ role: 'assistant', content: `${piece % 12 ? '' : '\n\n'}조각 ${piece} ` });
      await new Promise((done) => setTimeout(done, 10));
    }
    say({}, 'stop');
  }
  // The core tells how full the context is once the provider has counted.
  const usage = { prompt_tokens: 124_000, completion_tokens: 60, total_tokens: 124_060 };
  response.write(`data: ${JSON.stringify({ model: which, choices: [], usage })}\n\n`);
  response.end('data: [DONE]\n\n');
}

/**
 * The pairing screen as the core knows it (`screen.rs` of mixdog-reach): lines of JSON in and out. It goes on by itself, writes down what a
 * person would read, and types the digits that the test reads off the app.
 */
function screen(meeting) {
  return `#!${process.execPath}
const { existsSync, readFileSync, renameSync, writeFileSync } = require('node:fs');
const at = (name) => ${JSON.stringify(meeting)} + '/' + name;
const say = (type) => process.stdout.write(JSON.stringify({ type }) + '\\n');
const leave = (name, text) => { writeFileSync(at(name + '.new'), text); renameSync(at(name + '.new'), at(name)); };
let asked = false;
setInterval(() => say('alive'), 1000);
setInterval(() => {
  if (!asked || !existsSync(at('typed'))) return;
  asked = false;
  process.stdout.write(JSON.stringify({ type: 'typed', code: readFileSync(at('typed'), 'utf8').trim() }) + '\\n');
}, 50);
require('node:readline').createInterface({ input: process.stdin }).on('line', (line) => {
  const told = JSON.parse(line);
  if (told.type === 'look') say('ready');
  if (told.type === 'intro') say('start');
  if (told.type === 'code') leave('invitation', told.invitation);
  if (told.type === 'digits') { leave('asked', told.phone.name); asked = true; }
  if (told.type === 'ended') say(told.reason === 'different' ? 'leave' : 'newCode');
  if (told.type === 'paired') say('leave');
  if (told.type === 'bye') process.exit(0);
}).on('close', () => process.exit(0));
`;
}

/** A PDF of one page with a word on it. */
function pdf(word) {
  const drawn = `BT /F 48 Tf 72 700 Td (${word}) Tj ET`;
  const objects = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F 5 0 R >> >> >>',
    `<< /Length ${drawn.length} >>\nstream\n${drawn}\nendstream`,
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
  ];
  let text = '%PDF-1.4\n';
  const places = objects.map((object, at) => {
    const place = text.length;
    text += `${at + 1} 0 obj\n${object}\nendobj\n`;
    return `${String(place).padStart(10, '0')} 00000 n \n`;
  });
  const size = objects.length + 1;
  const table = `xref\n0 ${size}\n0000000000 65535 f \n${places.join('')}`;
  return `${text}${table}trailer\n<< /Size ${size} /Root 1 0 R >>\nstartxref\n${text.length}\n%%EOF\n`;
}

/** A port that nobody listens on: another core of this machine may have the usual one. */
async function freePort() {
  const server = createServer().listen(0);
  await once(server, 'listening');
  const { port } = server.address();
  server.close();
  await once(server, 'close');
  return port;
}

/** The core within a bundle, where it looks for the pairing screen: `coy-desktop` at the top, itself under `core/`. */
function bundle(core, root, meeting) {
  const folder = join(root, 'bundle', 'core');
  mkdirSync(folder, { recursive: true });
  mkdirSync(meeting);
  // The core is large, and reads what it runs JavaScript with from a file beside itself.
  for (const name of [basename(core), 'js-runtime.json'].filter((name) => existsSync(join(dirname(core), name)))) {
    try {
      linkSync(join(dirname(core), name), join(folder, name));
    } catch {
      copyFileSync(join(dirname(core), name), join(folder, name));
    }
  }
  const program = join(root, 'bundle', 'coy-desktop');
  writeFileSync(program, screen(meeting));
  chmodSync(program, 0o755);
  return join(folder, basename(core));
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    core: { type: 'string' },
    library: { type: 'string' },
    pair: { type: 'boolean' },
    pictures: { type: 'string' },
  },
});
if (!values.core || !values.library)
  throw new Error('name the core with --core and the folder of the library with --library');
const root = mkdtempSync(join(tmpdir(), 'coy-app-'));
const played = createServer(model).listen(0, '127.0.0.1');
await once(played, 'listening');
// Every call has to be asked about but those that only say how far the work is.
const decision = {
  hookEventName: 'PreToolUse',
  permissionDecision: 'ask',
  permissionDecisionReason: '파일을 만드는 명령입니다.',
};
const ask = {
  type: 'command',
  command: `echo '${JSON.stringify({ hookSpecificOutput: decision })}'`,
  shell: 'bash',
  timeout: 60,
};
const hooks = { hooks: { PreToolUse: [{ matcher: '^(?!todo$)', hooks: [ask] }] } };
const meeting = join(root, 'meeting');
const core = await startCore({
  staged: values.pair ? bundle(resolve(values.core), root, meeting) : resolve(values.core),
  root,
  readyTimeoutMs: 60_000,
  prepare: ({ dataDir }) => writeFileSync(join(dataDir, 'hooks.json'), JSON.stringify(hooks)),
});
let code = 1;
try {
  const provider = { schemaVersion: 2, name: 'Played', protocol: 'openai-chat', auth: 'none' };
  const baseURL = `http://127.0.0.1:${played.address().port}`;
  const { id } = await core.call('account/saveCustomProvider', { input: { ...provider, baseURL } });
  await core.call('config/completeOnboarding', { payload: {} });
  await core.call('route/set', { route: { provider: id, model: 'm', keepMainModel: false } });
  // A project with a file that a message can name, two that an answer names, and a commit to tell changes from.
  const work = join(root, 'work');
  mkdirSync(join(work, 'docs'), { recursive: true });
  writeFileSync(join(work, 'docs', '설계 문서.md'), '# 설계');
  writeFileSync(join(work, 'docs', '안내.md'), '# 안내\n\n**첫 줄**입니다.\n');
  writeFileSync(join(work, 'report.pdf'), pdf('Coy'));
  // A harmless project hook, separate from the person's approval hook above.
  mkdirSync(join(work, '.coy'));
  const project = { hooks: { PreToolUse: [{ matcher: 'read', hooks: [{ type: 'command', command: 'true' }] }] } };
  writeFileSync(join(work, '.coy', 'hooks.json'), JSON.stringify(project));
  const git = (...args) =>
    execFileSync('git', ['-C', work, '-c', 'user.name=t', '-c', 'user.email=t@localhost', ...args]);
  git('init', '-q', '-b', 'main');
  git('add', '.');
  git('commit', '-q', '-m', 'Begin');
  await core.call('project/create', { path: work });
  let leaving;
  if (values.pair) {
    // The access stays on after the pairing: without it the core listens for the pairing alone.
    await core.call('reach/write', { enabled: true, port: await freePort() });
    const look = { theme: 'dark', locale: 'ko', reducedMotion: true };
    await core.call('reach/pairing/start', { look });
    // The test asks for what a person or an agent does at the computer, by files too.
    const asked = (name) => {
      const file = join(meeting, name);
      if (!existsSync(file)) return undefined;
      const text = readFileSync(file, 'utf8');
      rmSync(file);
      return text;
    };
    const phone = async () => (await core.call('reach/read', {})).phones[0]?.id;
    const told = new Set();
    let busy = false;
    const see = async () => {
      const path = asked('send');
      if (path) await core.call('files/send', { phone: await phone(), path });
      if (asked('remove')) await core.call('reach/phone/remove', { id: await phone() });
      for (const { id, way, place } of (await core.call('files/list', {})).transfers) {
        if (way !== 'toComputer' || !place || told.has(id)) continue;
        told.add(id);
        writeFileSync(join(meeting, 'landed'), place);
      }
    };
    leaving = setInterval(() => {
      if (busy) return;
      busy = true;
      see()
        .catch((error) => console.error(`the computer's side: ${error.message}`))
        .finally(() => (busy = false));
    }, 100);
  }
  const { core: told, endpoints } = core.discovery;
  const gradle = spawn(
    join(APP, process.platform === 'win32' ? 'gradlew.bat' : 'gradlew'),
    [
      ':app:testDebugUnitTest',
      '--tests=*RealCoreTest*',
      `-PrealCore=${told.rpc.port} ${endpoints.session.token} ${told.version}`,
      `-PrealLibrary=${resolve(values.library)}`,
      ...(values.pair ? [`-PrealPairing=${meeting}`] : []),
      ...(values.pictures ? [`-Ppictures=${resolve(values.pictures)}`] : []),
      ...positionals,
    ],
    { cwd: APP, stdio: 'inherit' }
  );
  [code] = await once(gradle, 'close');
  clearInterval(leaving);
} finally {
  await core.stop();
  played.closeAllConnections();
  played.close();
  rmSync(root, { recursive: true, force: true });
}
process.exitCode = code;
