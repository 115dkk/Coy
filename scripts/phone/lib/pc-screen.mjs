// What a person at the PC sees and presses, for the phone lab. Everything is read from pictures of the screen, as eyes would, and
// pressed as fingers would: the pairing screen gives its code and its digits to nobody else.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { until } from './until.mjs';

const READER = fileURLToPath(new URL('read-screen.py', import.meta.url));

class PcScreen {
  constructor(evidence) {
    this.evidence = evidence;
    this.pictures = 0;
    // The threads of the text reader only stand in each other's way on a small machine.
    this.env = { ...process.env, OMP_THREAD_LIMIT: '1' };
  }

  next(name) {
    this.pictures += 1;
    return join(this.evidence, `${String(this.pictures).padStart(2, '0')}-pc-${name}.png`);
  }

  /** Waits until the person's own desktop is there again, with what is on it: a desktop that has the input can still be black. */
  async back(what, before, ms) {
    await until(what, async () => !(await this.covered()), ms);
    const looksAlike = async () => {
      const picture = await this.picture('own-desktop');
      // A picture of one colour is next to nothing as a PNG, and there is no need to know what a runner's desktop shows.
      if (statSync(picture).size * 10 > statSync(before).size) return true;
      await delay(1000);
      return false;
    };
    await until(`${what}, with something on it`, looksAlike, ms);
  }

  read(program, args) {
    return execFileSync(program, args, { env: this.env, maxBuffer: 1 << 26, stdio: ['ignore', 'pipe', 'inherit'] })
      .toString()
      .trim();
  }

  /** What a camera sees that is held at the square on the right of the card: the QR code, and later the digits. */
  square(picture) {
    return picture.replace(/\.png$/, '-square.png');
  }

  look(what, picture) {
    const python = process.env.COY_LAB_PYTHON ?? (process.platform === 'win32' ? 'python' : 'python3');
    return this.read(python, [READER, what, picture, this.square(picture)]);
  }

  /** The words of the QR code on the picture, or nothing. */
  code(picture) {
    return this.look('code', picture);
  }

  /** The six digits on the picture, or nothing. */
  digits(picture) {
    return this.look('digits', picture);
  }
}

/** An X server of its own with a window manager. The programs of the PC are started with `env`. */
export class X11Screen extends PcScreen {
  constructor(evidence) {
    super(evidence);
    this.children = [];
  }

  async open() {
    let number = 90;
    while (existsSync(`/tmp/.X11-unix/X${number}`)) number += 1;
    this.env.DISPLAY = `:${number}`;
    delete this.env.WAYLAND_DISPLAY;
    this.start('Xvfb', [`:${number}`, '-screen', '0', '1920x1080x24', '-nolisten', 'tcp', '-noreset']);
    for (let tries = 0; !existsSync(`/tmp/.X11-unix/X${number}`); tries += 1) {
      if (tries === 100) throw new Error('the X server did not start');
      await delay(100);
    }
    this.start('openbox', []);
    await delay(500);
    return this;
  }

  start(program, args) {
    const child = spawn(program, args, { env: this.env, stdio: 'ignore' });
    child.on('error', (error) => console.error(`${program}: ${error.message}`));
    this.children.push(child);
  }

  /** What the programs of the PC need to be shown here. */
  get programs() {
    return { DISPLAY: this.env.DISPLAY };
  }

  /** Whether the pairing screen is up, and where. X11 has one desktop for everybody: it is a window over all others there. */
  async covered() {
    try {
      const window = this.read('xdotool', ['search', '--onlyvisible', '--class', 'coy.desktop']).split('\n').at(-1);
      return window && `window ${window}`;
    } catch {
      return '';
    }
  }

  async picture(name) {
    const file = this.next(name);
    this.read('import', ['-window', 'root', file]);
    return file;
  }

  async press(...keys) {
    for (const key of keys) {
      this.read('xdotool', ['key', key]);
      await delay(150);
    }
  }

  async close() {
    for (const child of this.children) child.kill();
  }
}

/** The person's session of Windows, on whichever desktop has the input. */
export class WindowsScreen extends PcScreen {
  async open() {
    const script = fileURLToPath(new URL('windows-screen.ps1', import.meta.url));
    const flags = ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass'];
    this.child = spawn('powershell', [...flags, '-File', script], {
      stdio: ['pipe', 'pipe', 'inherit'],
    });
    this.answers = createInterface({ input: this.child.stdout })[Symbol.asyncIterator]();
    await this.answer('ready');
    return this;
  }

  get programs() {
    return {};
  }

  async answer(wanted) {
    const { value = 'it has ended', done } = await this.answers.next();
    if (done || !value.startsWith(wanted)) throw new Error(`the screen of Windows: ${value}`);
    return value.slice(wanted.length).trim();
  }

  ask(line) {
    this.child.stdin.write(`${line}\n`);
    return this.answer('ok');
  }

  /** Whether the pairing screen is up, and where: on a desktop of its own, apart from every other program. */
  async covered() {
    const desktop = await this.ask('desktop');
    return desktop !== 'Default' && `desktop ${desktop}`;
  }

  async picture(name) {
    const file = this.next(name);
    await this.ask(`picture ${file}`);
    return file;
  }

  async press(...keys) {
    for (const key of keys) {
      await this.ask(`press ${key}`);
      await delay(150);
    }
  }

  async close() {
    this.child?.kill();
  }
}

export const pcScreen = (evidence) =>
  process.platform === 'win32' ? new WindowsScreen(evidence) : new X11Screen(evidence);
