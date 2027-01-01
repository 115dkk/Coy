// The phone's core in a console (native/phone/crates/coy-soft-phone), as the phone lab uses it: the same connection, the same
// states and the same calls as the app has, without a screen.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync } from 'node:fs';
import { get } from 'node:http';
import { basename, dirname, join } from 'node:path';
import { text } from 'node:stream/consumers';
import { within } from '../../rust-core/lib/core-session.mjs';
import { HANG_MS, until } from './until.mjs';

export class SoftPhone {
  name = '실험실 휴대폰';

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

  async open() {}

  /** Takes the code that the PC shows, and answers the six digits. */
  async pair({ code }) {
    this.pairing = this.run('--name', this.name, 'pair', code);
    const { said } = this.pairing;
    return until('the digits on the phone', () => /^\d{6}$/m.exec(said.stdout)?.[0]);
  }

  async paired() {
    assert.equal(await this.pairing.end(), 0, this.pairing.said.stderr);
    const [host] = execFileSync(this.program, ['--store', this.store, 'hosts']).toString().trim().split('\t');
    this.host = ['--host', host];
  }

  async asks(...command) {
    const asking = this.run(...this.host, ...command);
    assert.equal(await asking.end(), 0, asking.said.stderr);
    return asking.said.stdout.trimEnd().split('\n');
  }

  /** Goes from where the computer lets one begin to the folder, which lies in the person's own, and chooses it. */
  async finds(folder) {
    const places = (await this.asks('places')).map((line) => line.split('\t'));
    const [home, drive] = ['home', 'drive'].map((kind) => places.find(([one]) => one === kind)?.[1]);
    assert.ok(home && drive, `a home and a drive among ${JSON.stringify(places)}`);
    const [[root, above], ...inRoot] = (await this.asks('look', drive)).map((line) => line.split('\t'));
    assert.deepEqual([root, above], [drive, '-'], 'nothing lies above a drive');
    const names = inRoot.map(([name]) => name);
    if (process.platform === 'win32') {
      assert.ok(names.includes('Users'), names.join(', '));
      for (const hidden of ['$Recycle.Bin', 'System Volume Information']) assert.ok(!names.includes(hidden), hidden);
    }
    // The folder of the person is the one that the lab made for them, or on Windows the real one that the system knows.
    const [[, parent], ...inside] = (await this.asks('look', dirname(folder))).map((line) => line.split('\t'));
    assert.notEqual(parent, '-');
    const found = inside.find(([name]) => name === basename(folder));
    assert.ok(found, `${basename(folder)} among ${JSON.stringify(inside)}`);
    const [chosen] = await this.asks('choose', found[1]);
    return `found ${chosen} by way of ${places.map(([kind, path]) => `${kind} ${path}`).join(', ')}`;
  }

  /** Starts a task, and is done once the first part of the answer is there. */
  async start(folder, text, first) {
    this.task = this.run(...this.host, 'new', folder, text);
    await this.task.hears('stdout', first);
    this.session = /^session (\S+)$/m.exec(this.task.said.stderr)[1];
    this.conversation = `> ${text}\n`;
  }

  /** What happens while the phone looks elsewhere. Here it only happens. */
  async meanwhile(happens) {
    await happens();
  }

  /** The task's answer is whole. */
  async answered(answer) {
    assert.equal(await this.task.end(), 0, this.task.said.stderr);
    this.conversation += `${answer}\n- done\n`;
    assert.equal(this.task.said.stdout, this.conversation);
  }

  /** Says something that needs leave, gives it, and reads the answer to its end. */
  async sayAndAllow(text, answer) {
    const turn = this.run(...this.host, 'say', this.session, text);
    await turn.hears('stderr', 'or deny?');
    turn.type('allow');
    assert.equal(await turn.end(), 0, turn.said.stderr);
    assert.ok(turn.said.stdout.endsWith(`${answer}\n- done\n`), turn.said.stdout);
    this.conversation += turn.said.stdout;
  }

  /** The way to the page, as a browser takes it. Who does not know its password gets nothing. */
  async opensPage(_, { address }) {
    const way = this.run(...this.host, 'page', new URL(address).port);
    await way.hears('stdout', '\n');
    const [, host, port, user, password] = /^proxy (\S+):(\d+) (\S+) (\S+)$/m.exec(way.said.stdout);
    const ask = async (headers) => {
      const [response] = await once(get({ host, port, path: address, headers, agent: false }), 'response');
      return [response.statusCode, await text(response)];
    };
    const [refused] = await ask({});
    assert.equal(refused, 407);
    const [status, page] = await ask({
      'proxy-authorization': `Basic ${Buffer.from(`${user}:${password}`).toString('base64')}`,
    });
    assert.equal(status, 200);
    assert.match(page, /new WebSocket/);
    way.stop();
    await way.end();
  }

  /** The whole conversation is there. */
  async readsAll() {
    const reading = this.run(...this.host, 'show', this.session);
    assert.equal(await reading.end(), 0, reading.said.stderr);
    assert.equal(reading.said.stdout, this.conversation);
  }

  /** The app has files of its own way (lib/app-phone.mjs): it is touched, and no program that ends. */
  files = {
    /** Into the session's folder. With an `id` it goes on with the file that was sent under it. */
    send: (path, id) =>
      this.run(...this.host, 'send-file', path, '--session', this.session, ...(id ? ['--transfer', id] : [])),
    receive: (folder) => this.run(...this.host, 'receive', folder),
    resume: async (id) => {
      const resuming = this.run(...this.host, 'resume-file', id);
      assert.equal(await resuming.end(), 0, resuming.said.stderr);
      assert.match(resuming.said.stdout, new RegExp(`^waiting\t${id}\t`));
    },
  };

  /** Asks for the sessions and answers why the PC does not let it in. */
  async refused() {
    const trying = this.run(...this.host, 'list');
    const why = await until('the refusal on the phone', () => /^closed: .*$/m.exec(trying.said.stderr)?.[0]);
    trying.stop();
    assert.equal(why, 'closed: Removed');
    return why;
  }

  async picture() {}
  async close() {}
}
