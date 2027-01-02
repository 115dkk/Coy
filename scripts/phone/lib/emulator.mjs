// An Android emulator as the phone lab uses it: started with a picture before its camera, looked at and touched through the lab's
// operator (native/phone/android/operator), which sees what a screen reader sees and puts touches where a finger would.
import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, createWriteStream, mkdtempSync, readdirSync, renameSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';

const run = promisify(execFile);
const OPERATOR = 'dev.dkk115.coy.operator';
/** Nothing that is asked of a phone takes this long, on a slow machine either. An emulator that hangs answers nobody, and says nothing. */
const ANSWER_MS = 90_000;

/** What the operator tells of one thing on the screen, as the lab names it. */
const words = (node) => [node.text, node.says].filter(Boolean).join(' ');
const middle = ([left, top, right, bottom]) => ({ x: (left + right) / 2, y: (top + bottom) / 2 });

/**
 * The node to put a finger on for something that is read: it itself or the next one that it is a part of, if that takes taps, else the
 * smallest one around it that does. What a button is called may be a part of it with a box of its own, and larger than what is left of the
 * button beside another one: by the boxes alone the finger went to the row in which both stand.
 */
export function tappable(nodes, node) {
  if (node.takesTaps) return node;
  for (let way = node.node ?? ''; way.includes('.'); ) {
    way = way.slice(0, way.lastIndexOf('.'));
    const over = nodes.find((one) => one.node === way);
    if (over?.takesTaps && over.app === node.app) return over;
  }
  const [left, top, right, bottom] = node.box;
  const around = nodes.filter(
    ({ box, takesTaps, app }) =>
      takesTaps && app === node.app && box[0] <= left && box[1] <= top && box[2] >= right && box[3] >= bottom
  );
  const size = ({ box }) => (box[2] - box[0]) * (box[3] - box[1]);
  return around.sort((a, b) => size(a) - size(b))[0] ?? node;
}

/**
 * The button that goes on waiting, where the phone says of a part of its own that it does not respond: such a card lies over the app.
 * Of Coy it is never put away.
 */
export function patience(nodes) {
  const card = nodes.find(({ text }) => /^(?!Coy\b).+ isn['’]t responding$/.test(text ?? ''));
  return card && nodes.find(({ text, app }) => text === 'Wait' && app === card.app);
}

export class Emulator {
  /**
   * @param {object} options
   * @param {string} options.sdk       the Android SDK's folder
   * @param {string} options.device    the virtual device, made beforehand
   * @param {string} options.evidence  where the pictures and the logs go
   * @param {string} options.camera    a picture file; what it holds when the camera opens is what the camera sees
   */
  constructor({ sdk, device, evidence, camera }) {
    Object.assign(this, { sdk, device, evidence, camera, pictures: 0 });
    this.serial = 'emulator-5554';
  }

  async adb(...args) {
    const program = join(this.sdk, 'platform-tools', 'adb');
    const { stdout } = await run(program, ['-s', this.serial, ...args], {
      maxBuffer: 1 << 28,
      encoding: 'buffer',
      timeout: ANSWER_MS,
      killSignal: 'SIGKILL',
    });
    return stdout;
  }

  async shell(...args) {
    return (await this.adb('shell', ...args)).toString().trim();
  }

  async start({ minutes = 8 } = {}) {
    const log = createWriteStream(join(this.evidence, 'emulator.txt'));
    const args = ['-avd', this.device, '-port', '5554', '-no-window', '-no-audio', '-no-boot-anim', '-no-snapshot'];
    args.push('-cores', '4', '-memory', '4096');
    args.push('-gpu', 'swiftshader_indirect', '-camera-back', `imagefile:${this.camera}`, '-camera-front', 'none');
    this.child = spawn(join(this.sdk, 'emulator', 'emulator'), args, {
      detached: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    this.child.stdout.pipe(log);
    this.child.stderr.pipe(log);
    const gone = once(this.child, 'exit').then(([code]) => {
      throw new Error(`the emulator ended (${code}); emulator.txt says why`);
    });
    gone.catch(() => {});
    const booted = async () => {
      for (const end = Date.now() + minutes * 60_000; Date.now() < end; await delay(2000)) {
        const done = await this.shell('getprop', 'sys.boot_completed').catch(() => '');
        // A phone that starts on a slow machine is busy, and says of its own parts that they do not respond. From here on it does not
        // say so; a card that came before stays until somebody answers it (`patience`).
        const still = await this.shell('settings', 'put', 'global', 'hide_error_dialogs', '1').then(
          () => true,
          () => false
        );
        if (done === '1' && still) return;
      }
      throw new Error(`the emulator had not started after ${minutes} minutes`);
    };
    await Promise.race([booted(), gone]);
    await this.shell('am', 'wait-for-broadcast-idle').catch(() => {});
    // Nothing moves for its own sake, so that what is read stands still.
    for (const scale of ['window_animation_scale', 'transition_animation_scale', 'animator_duration_scale'])
      await this.shell('settings', 'put', 'global', scale, '0');
    await this.shell('settings', 'put', 'system', 'screen_off_timeout', '1800000');
    await this.shell('input', 'keyevent', 'KEYCODE_WAKEUP');
    await this.shell('wm', 'dismiss-keyguard');
  }

  /**
   * Holds the phone before a picture. The emulator makes a landscape of what its camera sees and gives a phone that is held upright the
   * left 9/16 of it, so the picture stands where that part and the middle meet. The file is replaced as a whole, and a camera takes the
   * one that is there when it opens.
   */
  async showToCamera(picture) {
    const wall = ['-size', '1600x1200', 'xc:#202020'];
    const held = ['(', picture, '-resize', '640x480', ')', '-gravity', 'center', '-geometry', '-175+0', '-composite'];
    const next = `${this.camera}.new`;
    await run('convert', [
      ...wall,
      ...held,
      '-depth',
      '8',
      '-type',
      'TrueColor',
      '-define',
      'png:color-type=2',
      `png:${next}`,
    ]);
    renameSync(next, this.camera);
  }

  async operate(apk) {
    await this.adb('install', '-r', '-g', apk);
    const program = join(this.sdk, 'platform-tools', 'adb');
    this.operator = spawn(program, ['-s', this.serial, 'shell', 'am', 'instrument', '-w', `${OPERATOR}/.Operator`]);
    const port = (await this.adb('forward', 'tcp:0', 'localabstract:coy-operator')).toString().trim();
    for (let tries = 1; ; tries += 1) {
      await delay(1000);
      this.line = connect(Number(port), '127.0.0.1');
      this.answers = createInterface({ input: this.line })[Symbol.asyncIterator]();
      this.line.on('error', () => {});
      try {
        await this.ask({ do: 'look' });
        return;
      } catch (error) {
        // adb takes the connection before the operator listens, and then closes it.
        if (tries === 20) throw new Error(`the operator does not answer: ${error.message}`);
      }
    }
  }

  async ask(what) {
    if (this.lost) throw this.lost;
    this.line.write(`${JSON.stringify(what)}\n`);
    const patience = new AbortController();
    const silence = delay(ANSWER_MS, null, { signal: patience.signal }).then(() => {
      // A late answer must not be taken for that to the next question.
      this.lost = new Error(`the operator gave no answer to "${what.do}" within ${ANSWER_MS / 1000} s`);
      this.line.destroy();
      throw this.lost;
    });
    silence.catch(() => {});
    const { value, done } = await Promise.race([this.answers.next(), silence]).finally(() => patience.abort());
    if (done) throw new Error('the line to the operator ended');
    const answer = JSON.parse(value);
    if (answer.error) throw new Error(answer.error);
    return answer;
  }

  async look() {
    return (await this.ask({ do: 'look' })).nodes;
  }

  /** The first thing on the screen that says `what` (a text it has in it, or an expression), as soon as it is there. */
  async see(what, { seconds = 30, where = () => true } = {}) {
    const says = typeof what === 'string' ? (text) => text.includes(what) : (text) => what.test(text);
    let nodes = [];
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await delay(250)) {
      nodes = await this.look().catch(() => []);
      if (this.lost) throw this.lost;
      const wait = patience(nodes);
      if (wait) {
        console.log('a part of the phone did not respond, and was given time');
        await this.ask({ do: 'tap', ...middle(tappable(nodes, wait).box) });
        continue;
      }
      const found = nodes.find((node) => says(words(node)) && where(node));
      if (found) return { ...found, words: words(found), nodes };
    }
    const seen = nodes.map(words).filter(Boolean).join(' | ');
    throw new Error(`"${what}" was not on the phone's screen within ${seconds} s. It showed: ${seen}`);
  }

  async tap(what, options) {
    const seen = await this.see(what, options);
    // A card that has just come takes no touch in its first moment, as a person's finger would not be meant for it.
    await delay(600);
    // A page that is still sliding in would have the finger land on what stands beside. On a slow machine it may stand still for a moment on
    // its way, so once is not enough. Something that never rests is tapped in the end.
    let before;
    let still = 0;
    for (const end = Date.now() + 5000; ; await delay(150)) {
      const { nodes, ...node } = await this.see(what, options);
      const at = middle(tappable(nodes, node).box);
      still = before?.x === at.x && before.y === at.y ? still + 1 : 0;
      if (still === 2 || Date.now() > end) {
        await this.ask({ do: 'tap', ...at });
        return seen.words;
      }
      before = at;
    }
  }

  /**
   * Taps what leads to the screen with `next` on it. The app takes no touch where something has moved a moment ago, so that nobody hits what
   * they did not mean. A person whose touch leads nowhere touches it again.
   */
  async tapTo(what, next) {
    for (let more = 2; ; more -= 1) {
      await this.tap(what);
      try {
        return await this.see(next, { seconds: 10 });
      } catch (error) {
        if (this.lost || more === 0) throw error;
        console.log(`a tap on "${what}" led nowhere, and is made again`);
      }
    }
  }

  back() {
    return this.shell('input', 'keyevent', 'KEYCODE_BACK');
  }

  /**
   * Types into the field that is on the screen. When the screen changes between the look and the typing, the way to the field leads to something
   * else or to nothing, so it is looked for again.
   */
  type(text, options) {
    return this.toField({ do: 'type', text }, options);
  }

  async toField(what, { seconds = 10 } = {}) {
    let failure;
    for (const end = Date.now() + seconds * 1000; ; await delay(250)) {
      try {
        const field = (await this.look()).find(({ takesText }) => takesText);
        if (!field) throw new Error('there is no field to type into');
        const { done } = await this.ask({ ...what, node: field.node });
        if (done) return;
        throw new Error(`the field did not take the ${what.text === undefined ? 'file' : 'text'}`);
      } catch (error) {
        failure = error;
      }
      if (this.lost || Date.now() >= end) throw failure;
    }
  }

  /** The emulator takes the picture itself: Android 17's own screencap crashes in it without a graphics card. */
  async picture(name) {
    this.pictures += 1;
    const file = join(this.evidence, `${String(this.pictures).padStart(2, '0')}-phone-${name}.png`);
    const folder = mkdtempSync(join(tmpdir(), 'coy-phone-picture-'));
    const said = (await this.adb('emu', 'screenrecord', 'screenshot', folder)).toString().trim();
    const [taken] = readdirSync(folder);
    if (!taken) throw new Error(`the emulator took no picture of the phone: ${said}`);
    copyFileSync(join(folder, taken), file);
    return file;
  }

  /**
   * Waits until what the phone says is on its screen is painted there as well, and takes a picture of it. Something else that lies over it leaves
   * one colour in its place, and the phone still tells of it and lets it be tapped.
   */
  async painted(what, name, { seconds = 10 } = {}) {
    const end = Date.now() + seconds * 1000;
    for (let tries = 1; ; tries += 1) {
      const { box } = await this.see(what);
      const picture = await this.picture(name);
      const [left, top, right, bottom] = box;
      const place = `${right - left}x${bottom - top}+${left}+${top}`;
      const { stdout } = await run('convert', [
        picture,
        '-crop',
        place,
        '+repage',
        '-colorspace',
        'Gray',
        '-format',
        '%[fx:standard_deviation]',
        'info:',
      ]);
      if (Number(stdout) > 0.01) {
        console.log(`"${what}" is painted in picture ${tries} of it`);
        return picture;
      }
      if (Date.now() >= end)
        throw new Error(`"${what}" is said to be on the phone's screen, and is not painted: ${picture}`);
      await delay(1000);
    }
  }

  /** Has another app of the phone share a file of this computer: its sheet with the apps that take it opens. */
  share(file, type) {
    return this.lent(file, (there) => this.ask({ do: 'share', file: there, name: basename(file), type }));
  }

  /** Has another app of the phone copy a file of this computer, and pastes it into the field that is on the screen. */
  paste(file, type) {
    return this.lent(file, (there) => this.toField({ do: 'paste', file: there, name: basename(file), type }));
  }

  /** The operator reads a file from where the shell has it. */
  async lent(file, use) {
    const there = `/data/local/tmp/${basename(file)}`;
    await this.adb('push', file, there);
    await use(there);
    await this.shell('rm', there);
  }

  /** What everything goes over now: `WIFI`, `CELLULAR`, or nothing. */
  async way() {
    const said = await this.shell('dumpsys', 'connectivity');
    const [, network] = /Active default network: (\d+)/.exec(said) ?? [];
    const agent = said.split('\n').find((line) => network && line.includes(`NetworkAgentInfo{network{${network}}`));
    return /Transports: (\w+)/.exec(agent ?? '')?.[1];
  }

  /** The bytes that apps may still write. */
  async room() {
    const [, line] = (await this.shell('df', '-k', '/data')).split('\n');
    return Number(line.trim().split(/\s+/)[3]) * 1024;
  }

  /** Takes the network away from the phone, or gives it back. `ways`: mobile data alone, for one. */
  async network(on, ways = ['wifi', 'data']) {
    for (const way of ways) await this.shell('svc', way, on ? 'enable' : 'disable');
  }

  async close() {
    // Without a phone, logcat waits for one.
    if (this.child?.exitCode === null) {
      const log = await this.adb('logcat', '-d').catch(() => Buffer.alloc(0));
      writeFileSync(join(this.evidence, 'logcat.txt'), log);
    }
    this.line?.destroy();
    this.operator?.kill();
    if (this.child?.exitCode !== null) return;
    const gone = once(this.child, 'exit');
    await this.adb('emu', 'kill').catch(() => {});
    await Promise.race([gone, delay(20_000, null, { ref: false })]);
    // The program that was started runs another one, which can outlast it and hold its output.
    try {
      process.kill(-this.child.pid, 'SIGKILL');
    } catch {
      // All of them have ended.
    }
  }
}
