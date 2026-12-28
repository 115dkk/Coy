#!/usr/bin/env node
// What a person has in an older Coy they still have in a newer one, and again after going back (docs/adr/0032). The older core makes a home:
// conversations, settings, instructions, an agent, an automation. The newer core opens it, and everything that the older one told of it is asked
// again. Then an old conversation goes on in the newer core, and the older core opens the home once more, as "Go back" in the app does.
//   node scripts/check-update-keeps.mjs --old <folder of the older programs> --new <folder of the newer programs>
//   node scripts/check-update-keeps.mjs --released --new <folder>   takes the last release and v0.1.0 from GitHub in place of --old
// What the older core tells anew after a mere restart is no finding. A change that is meant stands in scripts/update-changes.json.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { EventEmitter, once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';
import { changesFor, lost, toOpen } from './update-keeps/compare.mjs';

const { values } = parseArgs({
  options: { old: { type: 'string' }, released: { type: 'boolean' }, new: { type: 'string' } },
});
assert(
  values.new && Boolean(values.old) !== Boolean(values.released),
  'usage: --old <folder> or --released, and --new <folder>'
);
const program = (folder) => resolve(folder, process.platform === 'win32' ? 'coyd.exe' : 'coyd');
const read = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
const { clientMethods } = read('../native/core/crates/mixdog-app-protocol/schema/method_table.json');
const changes = read('./update-changes.json');

// What these tell lies elsewhere: at a provider, in the network, on this computer or in the moment.
const ELSEWHERE =
  /^(account|connections|desktop|desktopPet|files|git|github|host|import|localProvider|media|pcAccess|reach|remoteAccess|takeover|tidy|update|usage|voice)\/|getNetworkProxy|listClaudePlugins|ChannelWorkerStatus/;
const TELLS = /\/(get|list|read|agentDefinitionPresence|archivedAgentIdentities|skillsStatus|pluginsStatus)/;
/** Every question about the home that needs no parameters: one that needs some is refused, and left out. */
const QUESTIONS = clientMethods
  .filter(({ method, mutation }) => mutation.kind === 'none' && TELLS.test(method) && !ELSEWHERE.test(method))
  .map(({ method }) => method);
const MUTATIONS = new Set(clientMethods.filter(({ mutation }) => mutation.kind !== 'none').map(({ method }) => method));

/** Mutations need a UUID of version 7. */
function opId() {
  const ms = Date.now().toString(16).padStart(12, '0');
  return `${ms.slice(0, 8)}-${ms.slice(8)}-7${randomUUID().slice(15)}`;
}

const MODEL = 'fixture';
const WORK = '#work';
const prompts = [];
/** The model. It uses three tools when it is asked to work, and answers everything else with a sentence. */
const model = createServer(async (request, response) => {
  let body = '';
  for await (const part of request.setEncoding('utf8')) body += part;
  if (request.method !== 'POST') {
    response.writeHead(200, { 'content-type': 'application/json' });
    return response.end(JSON.stringify({ data: [{ id: MODEL }] }));
  }
  const { messages, tools } = JSON.parse(body);
  if (tools?.length) prompts.push(JSON.stringify(messages));
  const last = messages.at(-1);
  response.writeHead(200, { 'content-type': 'text/event-stream' });
  const say = (delta, finish = null) =>
    response.write(
      `data: ${JSON.stringify({ model: MODEL, choices: [{ index: 0, delta, finish_reason: finish }] })}\n\n`
    );
  if (tools?.length && last.role === 'user' && JSON.stringify(last.content).includes(WORK)) {
    const calls = [
      ['edit', { file_path: 'made.txt', old_string: '', new_string: 'made\n' }],
      ['read', { file_path: 'README.md' }],
      ['shell', { command: 'echo done' }],
    ];
    const call = ([name, args], index) => ({
      index,
      id: `call_${prompts.length}_${index}`,
      type: 'function',
      function: { name, arguments: JSON.stringify(args) },
    });
    say({ role: 'assistant', tool_calls: calls.map(call) });
    say({}, 'tool_calls');
  } else {
    say({ role: 'assistant', content: tools?.length ? `Answer ${prompts.length}: **bold**, 한글.` : 'A title' });
    say({}, 'stop');
  }
  response.end('data: [DONE]\n\n');
});

/** Lets a core serve the home while `use` talks to it, and ends it as the app does. */
async function serve(folder, paths, use) {
  const child = spawn(program(folder), ['serve'], {
    env: isolatedEnv(paths, {
      COY_DAEMON_SKIP_MEMORY: '1',
      COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
      COY_DISABLE_PROVIDER_WARMUP: '1',
      COY_DISABLE_LIVE_CLI_VERSIONS: '1',
    }),
    cwd: paths.root,
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let said = '';
  child.stderr.setEncoding('utf8').on('data', (chunk) => (said = (said + chunk).slice(-20_000)));
  const exited = new Promise((done) => child.once('close', done));
  try {
    const core = await connect(child, paths);
    const answer = await use(core);
    core.close();
    const { control } = core.doc.core;
    const stop = await fetch(`http://127.0.0.1:${control.port}/mgmt/stop`, {
      method: 'POST',
      headers: { ...bearer(core.doc), 'Content-Type': 'application/json' },
      body: JSON.stringify({ mode: 'whenIdle', reason: 'quit' }),
    });
    assert(stop.ok, `stop: HTTP ${stop.status}`);
    assert.equal(await Promise.race([exited, delay(15_000, 'after 15 s', { ref: false })]), 0, 'how the core ended');
    return answer;
  } catch (error) {
    console.error(said);
    throw error;
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  }
}

const bearer = (doc) => ({ Authorization: `Bearer ${doc.endpoints.session.token}` });

async function connect(child, paths) {
  let doc;
  for (let tries = 0; !doc; tries += 1) {
    assert(child.exitCode === null && tries < 1200, 'the core does not serve');
    await delay(50);
    try {
      const state = JSON.parse(readFileSync(join(paths.runtimeRoot, 'daemon.json'), 'utf8'));
      if (state.pid === child.pid && state.core.state === 'serving') doc = state;
    } catch {
      // It is not written yet, or in part.
    }
  }
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, { headers: bearer(doc) });
  const news = new EventEmitter().setMaxListeners(0);
  const told = [];
  const waiting = new Map();
  socket.addEventListener('message', ({ data }) => {
    const frame = JSON.parse(data);
    if (!frame.method) return waiting.get(frame.id)?.(frame);
    told.push(frame);
    news.emit('told');
  });
  await once(socket, 'open');
  let last = 0;
  const ask = (method, params = {}) =>
    new Promise((done) => {
      const id = ++last;
      waiting.set(id, done);
      const all = MUTATIONS.has(method) ? { opId: opId(), ...params } : params;
      socket.send(JSON.stringify({ id, method, params: all }));
      setTimeout(done, 30_000, { error: 'no answer in 30 s' }).unref();
    });
  const call = async (method, params) => {
    const { error, result } = await ask(method, params);
    assert(!error, `${method}: ${JSON.stringify(error)}`);
    return result;
  };
  const hear = async (from, wanted) => {
    const until = Date.now() + 30_000;
    for (;;) {
      const found = told.slice(from).find(wanted);
      if (found) return found.params;
      assert(Date.now() < until, 'nothing came for 30 s');
      await Promise.race([once(news, 'told'), delay(250)]);
    }
  };
  const { version } = doc.core;
  const clientInfo = { name: 'update-keeps', version, kind: 'desktop' };
  await call('initialize', { clientInfo, capabilities: { approvalsInbox: true } });
  socket.send(JSON.stringify({ method: 'initialized' }));
  return {
    doc,
    version,
    ask,
    call,
    close: () => socket.close(),
    async open(threadId) {
      const from = told.length;
      await call('thread/resume', { threadId, window: { lastItems: 512 } });
      return hear(from, ({ method, params }) => method === 'thread/snapshot' && params.thread.id === threadId);
    },
    async say(threadId, prompt) {
      const [from, submittedAt] = [told.length, Date.now()];
      const options = { displayText: prompt, submittedAt, clientSubmissionId: `coy-desktop-${submittedAt}` };
      const { turnId } = await call('turn/start', { threadId, input: { prompt, options } });
      const ended = ({ method, params }) => method === 'turn/completed' && params.turn.id === turnId;
      assert.equal((await hear(from, ended)).turn.status, 'completed');
    },
  };
}

const TALKS = [
  { title: '첫 대화', says: ['안녕하세요', `${WORK} 파일을 만들어 주세요`, '다시 물어봅니다'] },
  { title: '둘째', says: ['하나'] },
  { title: '보관한 것', says: ['둘'], archived: true },
];
/** What the model of an old conversation has to read when it goes on: what was said, the person's name for themselves and their own rule. */
const READS = [...TALKS[0].says, '민아', 'Say it in one sentence.'];

/** Makes what a person has after some weeks. */
async function live({ ask, call, open, say, version }, workspace) {
  const { id: provider } = await call('account/saveCustomProvider', {
    input: {
      schemaVersion: 2,
      name: 'Local',
      protocol: 'openai-chat',
      baseURL: `http://127.0.0.1:${model.address().port}/v1`,
      auth: 'none',
      modelOverrides: { [MODEL]: { manual: true } },
    },
  });
  await call('config/completeOnboarding', { payload: { defaultRoute: { provider, model: MODEL } } });
  // An older core may not know one of these yet. It has nothing to lose there, then.
  const sets = [
    ['config/setProfile', { input: { title: '민아', experienceLevel: 'expert' } }],
    ['config/setCompactionSettings', { input: { auto: false } }],
    ['config/value/write', { path: 'autoMode', value: { enabled: true, rules: 'Nothing outside of the project.' } }],
    [
      'config/value/write',
      { path: 'commandRules', value: { allow: ['npm test'], deny: [{ command: 'dd', message: '안 됩니다.' }] } },
    ],
    ['config/value/write', { path: 'contextWindow', value: { default: 200_000 } }],
    ['config/setWhenStopped', { input: { by: 'nobody' } }],
    ['instructions/saveSystemRule', { input: { label: 'House rule', body: 'Say it in one sentence.' } }],
    [
      'agent/saveAgentDefinition',
      { payload: { name: 'Reviewer', description: 'Reads diffs', body: 'Read the diff.', kind: 'agent' } },
    ],
    ['mcp/addMcpServer', { input: { name: 'files', command: 'node', args: ['server.mjs'], enabled: false } }],
    [
      'skills/addSkill',
      { input: { name: 'release-notes', description: 'Writes notes', whenToUse: '', instructions: 'Name it.' } },
    ],
  ];
  for (const [method, params] of sets) {
    const { error } = await ask(method, params);
    if (error) console.log(`${version} has no ${params.path ?? method}: ${JSON.stringify(error)}`);
  }
  // One of Coy's own texts in the person's words: an update may change what Coy ships, and not this one.
  const { result: texts } = await ask('instructions/listInstructionFiles');
  const shipped = texts?.find?.(({ id }) => id === '25-editing');
  if (shipped) {
    const { group, id, revision } = shipped;
    await call('instructions/saveInstructionFile', {
      input: { group, id, body: 'Edit with care.', expectedRevision: revision },
    });
  }
  const threads = [];
  for (const { title, says, archived } of TALKS) {
    const { thread } = await call('thread/start', {
      kind: 'task',
      projectPath: workspace,
      draft: { projectPath: workspace },
      session: { toolProfile: 'interactive' },
    });
    await open(thread.id);
    for (const prompt of says) await say(thread.id, prompt);
    await call('thread/name/set', { threadId: thread.id, title });
    if (archived) await call('thread/archive', { threadId: thread.id });
    threads.push(thread.id);
  }
  // A release before side chats has no such method. Put an exchange beside the second thread so it is checked on downgrade too.
  const threadId = threads[1];
  if (!(await ask('sideChat/read', { threadId })).error) {
    await call('sideChat/send', { threadId, text: 'What happened here?' });
    for (let n = 0; ; n++) {
      const { exchanges } = await call('sideChat/read', { threadId });
      if (exchanges.at(-1)?.state === 'done') break;
      assert(n < 200 && exchanges.at(-1)?.state === 'running', JSON.stringify(exchanges));
      await delay(50);
    }
  }
  const intoThreadId = `sess_${randomUUID()}`;
  await call('thread/fork', { threadId: threads[0], intoThreadId });
  threads.push(intoThreadId);
  return threads;
}

/** Everything that a core tells of the home. */
async function look({ ask, open }, threads) {
  const seen = {};
  for (const method of QUESTIONS) {
    const { error, result } = await ask(method);
    if (!error) seen[method] = result;
  }
  for (const id of threads) await open(id);
  // What the core gathers of a conversation that was opened comes a moment after it.
  await delay(1500);
  for (const [index, id] of threads.entries()) {
    const { thread, items, state } = await open(id);
    seen[`conversation ${index}`] = { thread, items, state };
    const { result } = await ask('sideChat/read', { threadId: id });
    // Who would answer and the estimate depend on the current catalog and on how the current version renders the record.
    if (result?.exchanges?.length) seen[`side chat ${id}`] = { exchanges: result.exchanges, model: result.model };
  }
  return seen;
}

/** Holds the newer programs against the older ones, on a home of their own. */
async function check(older) {
  const root = mkdtempSync(join(tmpdir(), 'coy-keeps-'));
  try {
    const paths = isolatedPaths(root);
    for (const path of [
      paths.runtimeRoot,
      paths.dataDir,
      paths.appData,
      paths.localAppData,
      paths.tmp,
      paths.workspace,
    ])
      mkdirSync(path, { recursive: true });
    writeFileSync(join(paths.workspace, 'README.md'), '# demo\n');
    const made = await serve(older, paths, async (core) => {
      const threads = await live(core, paths.workspace);
      return { threads, version: core.version, seen: await look(core, threads) };
    });
    const again = await serve(older, paths, (core) => look(core, made.threads));
    const moves = new Set(lost(made.seen, again).map(({ path }) => path));
    const meant = changesFor(changes, made.version);
    let findings = 0;
    const compare = (when, seen) => {
      const all = lost(again, seen).filter(({ path }) => !moves.has(path));
      const found = all.filter(({ path }) => !meant.some((change) => change.test(path)));
      findings += found.length;
      console.log(
        `${when}: ${Object.keys(again).length} answers compared, ${all.length} changed, ${found.length} of them not meant`
      );
      for (const { path, was, is } of found)
        console.log(`  ${path}: ${JSON.stringify(was)?.slice(0, 200)} -> ${JSON.stringify(is)?.slice(0, 200)}`);
    };
    console.log(`${made.version} has made ${made.threads.length} conversations and the settings`);

    const [first, second] = made.threads;
    const next = await serve(values.new, paths, async (core) => {
      const seen = await look(core, made.threads);
      prompts.length = 0;
      await core.say(first, '새 버전에서 이어 갑니다');
      const forgotten = READS.filter((text) => !prompts[0]?.includes(text));
      return { version: core.version, seen, forgotten, items: (await core.open(first)).items };
    });
    compare(`Opened with ${next.version}`, next.seen);
    assert.deepEqual(next.forgotten, [], 'what the model of an old conversation does not read any more');

    const back = await serve(older, paths, async (core) => {
      const seen = await look(core, [second]);
      const { items } = await core.open(first);
      await core.say(second, '돌아온 뒤에 이어 갑니다');
      return { seen: { ...seen, 'conversation 1': seen['conversation 0'] }, items };
    });
    // The first conversation has grown meanwhile, and stands first in every list.
    delete back.seen['conversation 0'];
    for (const index of [0, 2, 3]) delete again[`conversation ${index}`];
    compare(`Back in ${made.version}`, back.seen);
    const texts = (items) =>
      items.filter(({ type }) => /Message$/.test(type)).map(({ text, content }) => text ?? content);
    assert.deepEqual(texts(back.items), texts(next.items), 'what was said in the newer version, read in the older one');
    assert.equal(findings, 0, 'an update takes something away that is in no list of changes that are meant');
  } finally {
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

const REPOSITORY = process.env.GITHUB_REPOSITORY ?? '115dkk/Coy';
/** curl goes through the proxy that is set, and stays within the runner's own programs. */
const curl = (args, input = '') =>
  execFileSync('curl', ['-sSfL', '--retry', '4', '--retry-all-errors', ...args], { input, maxBuffer: 1 << 26 });

/** The programs of a release, unpacked into a folder. */
function take(tag, folder) {
  mkdirSync(folder, { recursive: true });
  const archive = `coy-core-${tag.slice(1)}-${process.platform}-${process.arch}.tar.gz`;
  curl(['-o', join(folder, 'core.tar.gz'), `https://github.com/${REPOSITORY}/releases/download/${tag}/${archive}`]);
  // A relative name, because Git's tar takes a drive letter for a remote host.
  execFileSync('tar', ['-xzf', 'core.tar.gz'], { cwd: folder });
  return folder;
}

function released() {
  // The token comes in over the standard input: what stands on a command line is there for every program to read.
  const token = process.env.GH_TOKEN ? `Authorization: Bearer ${process.env.GH_TOKEN}\n` : '';
  const address = `https://api.github.com/repos/${REPOSITORY}/releases?per_page=100`;
  const releases = JSON.parse(curl(['-H', '@-', address], token));
  return toOpen(releases.filter(({ draft }) => !draft).map(({ tag_name }) => tag_name));
}

model.listen(0, '127.0.0.1');
await once(model, 'listening');
const downloads = mkdtempSync(join(tmpdir(), 'coy-older-'));
try {
  if (values.old) await check(values.old);
  else for (const tag of released()) await check(take(tag, join(downloads, tag)));
} finally {
  model.close();
  model.closeAllConnections();
  rmSync(downloads, { recursive: true, force: true, maxRetries: 5 });
}
