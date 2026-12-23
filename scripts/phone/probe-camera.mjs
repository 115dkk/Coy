// For one run only: whether the camera of another Android works.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { Emulator } from './lib/emulator.mjs';

const [code, evidence, app, operator] = process.argv.slice(2).map((path) => resolve(path));
mkdirSync(evidence, { recursive: true });
const phone = new Emulator({ sdk: process.env.ANDROID_HOME, device: 'lab37', evidence, camera: join(evidence, 'camera.png') });
let said;
try {
  await phone.showToCamera(code);
  await phone.start({ minutes: 3 });
  await phone.operate(operator);
  await phone.adb('install', '-r', '-g', app);
  await phone.shell('cmd', 'locale', 'set-app-locales', 'dev.dkk115.coy', '--locales', 'ko');
  await phone.shell('am', 'start', '-W', '-n', 'dev.dkk115.coy/.MainActivity');
  await delay(3000);
  await phone.tap(/^컴퓨터 연결$/);
  await delay(8000);
  const seen = await phone.picture('after');
  said = execFileSync('convert', [seen, '-crop', '600x500+240+450', '-colorspace', 'gray', '-format', '%[fx:mean]', 'info:'], { encoding: 'utf8' });
} catch (error) {
  said = error.message;
}
console.log(`Android 17.0, light in the finder: ${said}`);
writeFileSync(join(evidence, 'said.txt'), said);
await phone.close();
