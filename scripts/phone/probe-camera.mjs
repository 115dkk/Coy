// For one run only: where the virtual camera stands still, and which way of running the emulator does not.
import { execFileSync, spawnSync } from 'node:child_process';
import { appendFileSync, copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { Emulator } from './lib/emulator.mjs';

const [code, evidence, app, operator] = process.argv.slice(2).map((path) => resolve(path));
const sdk = process.env.ANDROID_HOME;
mkdirSync(evidence, { recursive: true });
const code24 = join(evidence, 'code24.png');
execFileSync('convert', [code, '-resize', '1280x960', '-type', 'TrueColor', '-define', 'png:color-type=2', code24]);

const ways = [
  { name: 'stacks', gpu: 'swiftshader_indirect', stacks: true },
  { name: 'swangle', gpu: 'swangle_indirect' },
  { name: 'window', gpu: 'swiftshader_indirect', window: true },
  { name: 'lavapipe', gpu: 'lavapipe' },
  { name: 'android-36', gpu: 'swiftshader_indirect', device: 'lab36' },
];
for (const way of ways) {
  const own = join(evidence, way.name);
  mkdirSync(own, { recursive: true });
  const say = (text) => {
    console.log(`[${new Date().toISOString().slice(11, 19)}] ${way.name}: ${text}`);
    appendFileSync(join(own, 'said.txt'), `${text}\n`);
  };
  const phone = new Emulator({ sdk, device: way.device ?? 'lab', evidence: own, camera: join(own, 'camera.png') });
  Object.assign(phone, { gpu: way.gpu, window: way.window });
  copyFileSync(code24, phone.camera);
  try {
    await phone.start({ minutes: 3 });
    await phone.operate(operator);
    await phone.adb('install', '-r', '-g', app);
    await phone.shell('cmd', 'locale', 'set-app-locales', 'dev.dkk115.coy', '--locales', 'ko').catch(() => {});
    await phone.shell('am', 'force-stop', 'dev.dkk115.coy');
    await phone.shell('am', 'start', '-W', '-n', 'dev.dkk115.coy/.MainActivity');
    await delay(3000);
    for (let tries = 0; tries < 3; tries += 1) {
      const words = (await phone.look()).map((node) => [node.text, node.says].filter(Boolean).join(' '));
      if (!words.some((text) => text.includes('컴퓨터의 Coy를 휴대폰에서') || text.includes('Coy on your phone'))) break;
      await phone.tap(/^(컴퓨터 연결|Connect a computer)$/);
      await delay(2000);
    }
    await delay(6000);
    const seen = await phone.picture('after');
    const light = execFileSync('convert', [seen, '-crop', '600x500+240+450', '-colorspace', 'gray', '-format', '%[fx:mean]', 'info:']);
    say(`light in the finder: ${light}`);
    say((await phone.look()).map((node) => [node.text, node.says].filter(Boolean).join(' ')).filter(Boolean).slice(7).join(' | '));
    if (way.stacks) {
      const host = execFileSync('pgrep', ['-f', 'qemu-system-x86_64'], { encoding: 'utf8' }).trim().split('\n');
      for (const pid of host) {
        const { stdout, stderr } = spawnSync('sudo', ['gdb', '-p', pid, '-batch', '-ex', 'thread apply all bt 25'], { maxBuffer: 1 << 28, timeout: 80_000 });
        writeFileSync(join(own, `host-${pid}.txt`), Buffer.concat([stdout, stderr]));
      }
      await phone.adb('root');
      await delay(4000);
      await phone.adb('wait-for-device');
      const processes = await phone.shell('ps', '-A', '-o', 'PID,NAME');
      for (const [, pid, name] of processes.matchAll(/^\s*(\d+)\s+(\S*camera\S*|dev\.dkk115\.coy)\s*$/gm))
        writeFileSync(join(own, `phone-${name}.txt`), await phone.shell('debuggerd', '-b', pid));
    }
  } catch (error) {
    say(`failed: ${error.message.slice(0, 400)}`);
  }
  await phone.close();
  await delay(6000);
}
