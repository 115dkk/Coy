// What a person at the PC sees and presses, for the phone lab. Everything is read from pictures of the screen, as eyes would, and
// pressed as fingers would: the pairing screen gives its code and its digits to nobody else.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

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

  read(program, args) {
    return execFileSync(program, args, { env: this.env, maxBuffer: 1 << 26, stdio: ['ignore', 'pipe', 'ignore'] })
      .toString()
      .trim();
  }

  /** What a camera sees that is held at the square on the right of the card, where the QR code is first and then the digits. */
  square(picture) {
    const file = picture.replace(/\.png$/, '-square.png');
    this.cut(picture, file, { width: 400, height: 300, x: 20, y: -163 });
    return file;
  }

  /** The six digits on the picture, or nothing. The reader gets the square alone: in a whole screen, mostly empty, it finds no text. */
  digits(picture) {
    return this.read('tesseract', [this.square(picture), '-', '--psm', '6', '-l', 'eng'])
      .split(/\r?\n/)
      .map((line) => line.replace(/\s/g, ''))
      .find((line) => /^\d{6}$/.test(line));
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

  /** X11 has one desktop for everybody. */
  async desktop() {
    return 'Default';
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

  /** The words of the QR code on the picture, or nothing. */
  code(picture) {
    try {
      return this.read('zbarimg', ['--quiet', '--raw', '-Sdisable', '-Sqrcode.enable', picture]);
    } catch {
      return '';
    }
  }

  /** Cuts out a part of the picture, `x` and `y` from its middle. */
  cut(picture, to, { width, height, x, y }) {
    const at = [x + width / 2, y + height / 2].map((n) => (n < 0 ? n : `+${n}`)).join('');
    this.read('convert', [picture, '-gravity', 'center', '-crop', `${width}x${height}${at}`, '+repage', to]);
  }

  async close() {
    for (const child of this.children) child.kill();
  }
}

/** The person's session of Windows, on whichever desktop has the input. */
export class WindowsScreen extends PcScreen {
  async open() {
    const script = fileURLToPath(new URL('windows-screen.ps1', import.meta.url));
    this.child = spawn('pwsh', ['-NoLogo', '-NoProfile', '-NonInteractive', '-File', script], {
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

  /** The name of the desktop that has the input: `Default` for the person's own. */
  desktop() {
    return this.ask('desktop');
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

  code(picture) {
    const read =
      'import sys, zxingcpp\nfrom PIL import Image\nprint(*(c.text for c in zxingcpp.read_barcodes(Image.open(sys.argv[1]))))';
    return this.read('python', ['-c', read, picture]);
  }

  cut(picture, to, { width, height, x, y }) {
    const cut =
      'import sys\nfrom PIL import Image\nfile, to, w, h, x, y = sys.argv[1], sys.argv[2], *map(int, sys.argv[3:])\n' +
      'image = Image.open(file)\nx, y = x + image.width // 2, y + image.height // 2\nimage.crop((x, y, x + w, y + h)).save(to)';
    this.read('python', ['-c', cut, picture, to, ...[width, height, x, y].map(String)]);
  }

  async close() {
    this.child?.kill();
  }
}

export const pcScreen = (evidence) =>
  process.platform === 'win32' ? new WindowsScreen(evidence) : new X11Screen(evidence);
