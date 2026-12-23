// The app as it is released, in an emulator, as the phone lab uses it: looked at and touched as a person would (lib/emulator.mjs).
// Its camera sees the picture that was taken of the PC's screen. The words are those of the app in Korean
// (native/phone/android/app/src/main/res/values-ko).
import { setTimeout as delay } from 'node:timers/promises';
import { basename, join } from 'node:path';
import { Emulator } from './emulator.mjs';

const APP = 'dev.dkk115.coy';
const word = (text) => new RegExp(`^${text}$`);
/** An answer as it is read: its Markdown is drawn. */
const drawn = (answer) => answer.replaceAll('**', '');

export class AppPhone {
  constructor({ sdk, device, app, operator, evidence, folder }) {
    Object.assign(this, { app, operator });
    this.emulator = new Emulator({ sdk, device, evidence, camera: join(folder, 'camera.png') });
  }

  /** Starts the phone and installs the app. `before`: what the camera sees until it is held at a code. */
  async open({ before }) {
    const { emulator } = this;
    await emulator.showToCamera(before);
    await emulator.start();
    await emulator.operate(this.operator);
    // The permissions the app asks for are given beforehand: the system's own questions are not what is tried here.
    await emulator.adb('install', '-r', '-g', this.app);
    await emulator.shell('cmd', 'locale', 'set-app-locales', APP, '--locales', 'ko');
    this.name = await emulator.shell('getprop', 'ro.product.model');
    await this.launch();
    await emulator.see('컴퓨터의 Coy를 휴대폰에서');
    await emulator.picture('welcome');
  }

  async launch() {
    await this.emulator.shell('am', 'start', '-W', '-n', `${APP}/.MainActivity`);
  }

  /** Holds the camera at the PC's screen, and answers the six digits. */
  async pair({ picture }) {
    const { emulator } = this;
    await emulator.showToCamera(picture);
    // A phone that has just started can miss a touch, and a person touches again.
    for (let tries = 1; ; tries += 1) {
      await emulator.tap(word('컴퓨터 연결'));
      const opened = await emulator.see(/코드를 비추세요/, { seconds: 8 }).catch((error) => error);
      if (!(opened instanceof Error)) break;
      if (tries === 3) throw opened;
    }
    const { words } = await emulator.see(/\d(, \d){5}/, { seconds: 60 });
    await emulator.picture('digits');
    return /\d(, \d){5}/.exec(words)[0].replaceAll(', ', '');
  }

  async paired() {
    await this.emulator.see(/에 연결했습니다$/);
    await this.emulator.picture('paired');
    await this.emulator.tap(word('시작하기'));
  }

  async start(folder, text, first) {
    const { emulator } = this;
    await emulator.tap('새 작업');
    await emulator.tap('프로젝트 없음');
    await emulator.tap(basename(folder));
    await emulator.type(text);
    await emulator.tap(word('시작'));
    // The new task is on the list, under what was asked until it has a title.
    await emulator.picture('started');
    await emulator.tap(/숫자 세기|하나부터/);
    await emulator.see(first.trim());
    await emulator.picture('answering');
  }

  /** The phone has no network while something happens, and gets it back. */
  async meanwhile(happens) {
    const { emulator } = this;
    await emulator.network(false);
    await emulator.see(/네트워크에 연결되어 있지 않습니다|다시 연결 중/);
    await emulator.picture('without-network');
    await happens();
    await delay(2000);
    await emulator.network(true);
  }

  async answered(answer) {
    await this.emulator.see(drawn(answer));
    // The end of a turn that only answered: the time stands under it.
    await this.emulator.see(/^(오전|오후)\s\d+:\d+$/);
    await this.emulator.picture('answered');
    this.said = [answer];
  }

  async sayAndAllow(text, answer) {
    const { emulator } = this;
    await emulator.type(text);
    await emulator.tap(word('보내기'));
    await emulator.see(word('거부'));
    await emulator.picture('asks');
    await emulator.tap(word('허용'));
    await emulator.see(drawn(answer));
    await emulator.picture('allowed');
    this.said.push(answer);
  }

  /** The app is thrown out of the memory, started again, and has the conversation. */
  async readsAll() {
    const { emulator } = this;
    await emulator.shell('am', 'force-stop', APP);
    await this.launch();
    await emulator.tap(/숫자 세기|하나부터/);
    for (const answer of this.said) await emulator.see(drawn(answer));
    await emulator.picture('read-again');
  }

  async refused() {
    const { words } = await this.emulator.see(/에서 이 휴대폰을 제거했습니다/);
    await this.emulator.picture('removed');
    return words;
  }

  picture(name) {
    return this.emulator.picture(name);
  }

  close() {
    return this.emulator.close();
  }
}
