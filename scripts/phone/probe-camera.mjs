// For one run only: which picture before which virtual camera the app reads.
import { execFileSync } from 'node:child_process';
import { appendFileSync, copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { Emulator } from './lib/emulator.mjs';

const [code, evidence, app, operator] = process.argv.slice(2).map((path) => resolve(path));
const sdk = process.env.ANDROID_HOME;
mkdirSync(evidence, { recursive: true });
const make = (name, ...args) => {
  const file = join(evidence, name);
  execFileSync('convert', [...args, file]);
  return file;
};
const code24 = make('code24.png', code, '-resize', '1280x960', '-type', 'TrueColor', '-define', 'png:color-type=2');
const other24 = make('other24.png', '-size', '1280x960', 'plasma:red-blue', '-type', 'TrueColor', '-define', 'png:color-type=2');
const codeJpg = make('code.jpg', code24);
const posters = join(sdk, 'emulator', 'resources', 'Toren1BD.posters');
copyFileSync(posters, `${posters}.kept`);

const ways = [
  { name: 'image-code24', camera: 'png', first: code24 },
  { name: 'image-other-then-code', camera: 'png', first: other24, then: code24 },
  { name: 'image-jpg', camera: 'jpg', first: codeJpg },
  { name: 'scene', scene: true },
];
for (const way of ways) {
  const own = join(evidence, way.name);
  mkdirSync(own, { recursive: true });
  const say = (text) => {
    console.log(`[${new Date().toISOString().slice(11, 19)}] ${way.name}: ${text}`);
    appendFileSync(join(own, 'said.txt'), `${text}\n`);
  };
  const phone = new Emulator({ sdk, device: 'lab', evidence: own, camera: join(own, `camera.${way.camera ?? 'png'}`) });
  if (way.scene) {
    phone.back = 'virtualscene';
    writeFileSync(posters, `poster wall\nsize 2 2\nposition 0 0 -1.5\nrotation 0 0 0\ndefault poster.png\n`);
    copyFileSync(code24, join(sdk, 'emulator', 'resources', 'poster.png'));
  } else copyFileSync(way.first, phone.camera);
  try {
    await phone.start({ minutes: 3 });
    await phone.operate(operator);
    await phone.adb('install', '-r', '-g', app);
    await phone.shell('cmd', 'locale', 'set-app-locales', 'dev.dkk115.coy', '--locales', 'ko');
    await phone.shell('am', 'force-stop', 'dev.dkk115.coy');
    await phone.shell('am', 'start', '-W', '-n', 'dev.dkk115.coy/.MainActivity');
    if (way.then) phone.showToCamera(way.then);
    await phone.tap(/^컴퓨터 연결$/);
    for (const seconds of [4, 8]) {
      await delay(seconds * 1000);
      await phone.picture(`after-${seconds}`);
      say((await phone.look()).map((node) => [node.text, node.says].filter(Boolean).join(' ')).filter(Boolean).join(' | '));
    }
  } catch (error) {
    say(`failed: ${error.message.slice(0, 400)}`);
  }
  await phone.close();
  await delay(6000);
}
