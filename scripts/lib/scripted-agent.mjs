// An agent whose model is a list of steps, for the checks of packed programs (check-bundle-agent.mjs, check-bundle-shell.mjs,
// browser-extension/check.mjs). Every action goes from the model through the core to a page or a shell and back. Only the far end of the connection
// to the model is a fixture.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Mutations require UUIDv7. Keep the random tail and variant, replacing the timestamp and version.
function opId() {
  const ms = Date.now().toString(16).padStart(12, '0');
  return `${ms.slice(0, 8)}-${ms.slice(8)}-7${randomUUID().slice(15)}`;
}

export async function listens(handler) {
  const server = createServer(handler).listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server;
}

const words = (content) =>
  typeof content === 'string' ? content : content.map((part) => part.text ?? `[${part.type}]`).join('\n');

/**
 * What of `todo`, a list of `[action, input, expected]`, went otherwise. An answer that is an error has to be expected as one: its pattern begins
 * with `^Error`.
 */
function wrong(todo, answers) {
  return todo.flatMap(([action, input, expected], step) => {
    const got = answers[step] ?? 'nothing';
    if (expected.test(got) && (!got.startsWith('Error') || expected.source.startsWith('^Error'))) return [];
    return [`${action} ${JSON.stringify(input)}\n  expected ${expected}, got: ${got.slice(0, 1500)}`];
  });
}

/** The browser is one of the tools that a model gets on demand. */
const inBrowser = (action, input) => ({
  name: 'call_tool',
  arguments: JSON.stringify({ name: 'browser', arguments: { action, input } }),
});

/** `callOf` makes the model's call of a step; `heard` gets each request that the core makes of the model. */
export async function scriptedAgent({ callOf = inBrowser, heard = () => {} } = {}) {
  const { promise: failed, reject: fail } = Promise.withResolvers();
  failed.catch(() => {});
  /** By the prompt of its turn: what the agent does, and what came back of each step. */
  const turns = new Map();
  const model = await listens(async (request, response) => {
    try {
      let text = '';
      for await (const chunk of request) text += chunk;
      if (request.method !== 'POST') return response.end(JSON.stringify({ data: [{ id: 'fixture' }] }));
      const said = JSON.parse(text);
      heard(said);
      const { messages } = said;
      const asked = messages.filter(({ role }) => role === 'user').map(({ content }) => words(content));
      const { todo, answers } = [...turns].findLast(([prompt]) => asked.some((words) => words.includes(prompt)))[1];
      // A conversation goes on from its earlier turns.
      const since = messages.findLastIndex(
        ({ role, content }) => role === 'user' && /Use the page/.test(words(content))
      );
      const done = messages.slice(since).filter(({ role }) => role === 'tool');
      const last = messages.at(-1);
      // A picture comes in a message of its own after the answer.
      if (done.length)
        answers[done.length - 1] = words(done.at(-1).content) + (last.role === 'user' ? words(last.content) : '');
      const [action, input] = todo[done.length] ?? [];
      const call = action && callOf(action, input);
      const delta = call
        ? { tool_calls: [{ index: 0, id: `call_${done.length}`, type: 'function', function: call }] }
        : { content: 'Done.' };
      response.writeHead(200, { 'content-type': 'text/event-stream' });
      for (const choice of [
        { delta: { role: 'assistant', ...delta }, finish_reason: null },
        { delta: {}, finish_reason: call ? 'tool_calls' : 'stop' },
      ])
        response.write(`data: ${JSON.stringify({ model: 'fixture', choices: [{ index: 0, ...choice }] })}\n\n`);
      response.end('data: [DONE]\n\n');
    } catch (error) {
      response.writeHead(400).end();
      fail(error);
    }
  });
  const project = mkdtempSync(join(tmpdir(), 'coy-agent-page-'));
  let provider;

  const asks = (call) => async (method, params) => {
    const { result, error } = await call(method, params);
    assert(!error, `${method}: ${JSON.stringify(error)}`);
    return result;
  };

  /** A new conversation. */
  async function begin({ call }) {
    const ask = asks(call);
    if (!provider) {
      const input = {
        schemaVersion: 2,
        name: 'Local',
        protocol: 'openai-chat',
        baseURL: `http://127.0.0.1:${model.address().port}/v1`,
        auth: 'none',
        modelOverrides: { fixture: { manual: true } },
      };
      provider = await ask('account/saveCustomProvider', { opId: opId(), input });
      const defaultRoute = { provider: provider.id, model: 'fixture' };
      await ask('config/completeOnboarding', { opId: opId(), payload: { defaultRoute } });
    }
    const { thread } = await ask('thread/start', {
      opId: opId(),
      kind: 'task',
      projectPath: project,
      draft: { projectPath: project },
      session: { toolProfile: 'interactive' },
    });
    await ask('thread/resume', { threadId: thread.id, window: { lastItems: 512 } });
    return thread.id;
  }

  /** One turn that does `todo`. `answers` says yes, no or `'always'` to what the person is asked about. What they were asked about comes back. */
  async function use({ call, hears, answer, signal }, threadId, name, todo, answers = () => true) {
    const asked = [];
    const ended = hears(({ id, method, params }) => {
      const own = method === 'item/tool/requestApproval' && params.name === 'own_browser';
      if (own || method === 'item/browser/requestApproval') {
        asked.push(own ? params.name : params.action);
        const said = answers(params);
        answer(id, { approved: !!said, ...(said === 'always' && { remember: said }) });
      }
      return method === 'turn/completed' && params.threadId === threadId && params.turn;
    });
    const [prompt, at, got] = [`Use the page ${name}.`, Date.now(), []];
    turns.set(prompt, { todo, answers: got });
    const options = { displayText: prompt, submittedAt: at, clientSubmissionId: `coy-desktop-${at}` };
    await asks(call)('turn/start', { opId: opId(), threadId, input: { prompt, options } });
    const late = new Promise((_, reject) => {
      const end = () => reject(new Error(`no end after ${got.length} steps: ${got.at(-1)}`));
      signal.addEventListener('abort', end, { once: true });
    });
    const turn = await Promise.race([ended, failed, late]);
    assert.equal(turn.status, 'completed', JSON.stringify(turn.error));
    const failures = wrong(todo, got);
    assert.equal(
      failures.length,
      0,
      `${name}: ${failures.length} of ${todo.length} steps failed\n${failures.join('\n')}`
    );
    return asked;
  }

  function close() {
    model.closeAllConnections();
    model.close();
    rmSync(project, { recursive: true, force: true, maxRetries: 5 });
  }
  return { begin, use, close, project };
}
