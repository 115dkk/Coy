// The app as it is released, in an emulator, as the phone lab uses it: looked at and touched as a person would (lib/emulator.mjs).
// Its camera sees the picture that was taken of the PC's screen. The words are those of the app in Korean
// (native/phone/android/app/src/main/res/values-ko).
import { statSync } from 'node:fs';
import { basename, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { Emulator } from './emulator.mjs';
import { until } from './until.mjs';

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

  /** From the field for a new task to a folder that lies in the person's own: over the drives, back, and into it. */
  async finds(folder) {
    const { emulator } = this;
    await emulator.tap('새 작업');
    await emulator.tap('프로젝트 없음');
    await emulator.tap(word('다른 폴더 선택'));
    await emulator.see(word(basename(folder)));
    await emulator.tap(word('드라이브와 폴더 목록'));
    await emulator.see(word('드라이브'));
    await emulator.picture('places');
    await emulator.tap(word('/'));
    await emulator.see(word('etc'));
    await emulator.back();
    await emulator.tap(word(basename(folder)));
    await emulator.see(word('하위 폴더 없음'));
    await emulator.picture('folder');
    await emulator.tap(word('이 폴더 선택'));
    return `found ${basename(folder)} with a finger, and went back once`;
  }

  async start(_folder, text, first) {
    const { emulator } = this;
    await emulator.type(text);
    await emulator.picture('new-task');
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
    // Mobile data is there first. A file that is shared then has to be asked about.
    await until('the Wi-Fi again', async () => (await emulator.way()) === 'WIFI');
  }

  async answered(answer) {
    await this.emulator.see(drawn(answer));
    // The end of a turn that only answered: the time stands under it.
    await this.emulator.see(/^(오전|오후)\s\d+:\d+$/);
    await this.emulator.picture('answered');
    this.said = [answer];
  }

  /** `picture`: one that was copied in another app goes with the message, from the clipboard. */
  async sayAndAllow(text, answer, picture) {
    const { emulator } = this;
    await emulator.paste(picture, 'image/png');
    await emulator.see('사진 1');
    await emulator.type(text);
    await emulator.picture('message-with-picture');
    await emulator.tap(word('보내기'));
    await emulator.see(word('거부'));
    await emulator.picture('asks');
    await emulator.tap(word('허용'));
    await emulator.see(drawn(answer));
    await emulator.picture('allowed');
    this.said.push(answer);
  }

  /** Asks where the page is, and touches the address in the answer. The title is the page's own, which its server has sent to it. */
  async opensPage(text, { address, title }) {
    const { emulator } = this;
    await emulator.type(text);
    await emulator.tap(word('보내기'));
    await emulator.see(word(address));
    this.said.push(address);
    // The end of the turn is there as well, after which nothing moves.
    await delay(3000);
    for (let more = 2; ; more -= 1) {
      const { box } = await emulator.see(word(address));
      // The line may be as wide as the screen. The address stands at its beginning.
      await emulator.ask({ do: 'tap', x: box[0] + 60, y: (box[1] + box[3]) / 2 });
      const opened = await emulator.see(word(title), { seconds: 20 }).catch((error) => error);
      if (!(opened instanceof Error)) break;
      await emulator.picture('no-page');
      if (more === 0 || emulator.lost) throw opened;
    }
    await emulator.painted(word('닫기'), 'page');
    await emulator.tapTo(word('닫기'), word(address));
  }

  /** Shares a file of another app with the computer, as it stands: into the conversation of a moment ago. */
  async share(file, type) {
    const { emulator } = this;
    await emulator.share(file, type);
    // The app copies a share of up to a tenth of the room that is left. A larger one it only borrows, and loses when it is thrown out.
    const [size, room] = [statSync(file).size, await emulator.room()];
    if (size > room / 10) throw new Error(`the phone has ${room} bytes left, too few for a share of ${size}`);
    const sheet = '컴퓨터로 보내기';
    const either = /^Coy$|컴퓨터로 보내기/;
    const { words } = await emulator.see(either, { seconds: 15 }).catch(async () => {
      // The phone shows the first few apps that take the file. The others are further down.
      await emulator.shell('input', 'swipe', '540', '1900', '540', '700', '400');
      return emulator.see(either);
    });
    if (!words.includes(sheet)) {
      await emulator.picture('share-sheet');
      await emulator.tap(word('Coy'));
    }
    await emulator.see(sheet);
    await emulator.see(basename(file));
    await emulator.picture('share');
    await emulator.tap(word('보내기'));
  }

  /** The app, thrown out of the memory first when it is to begin `anew`, with what the files say on its first screen. */
  async sees(what, { anew = false } = {}) {
    if (anew) {
      // What was shared a moment ago is written down by then.
      await delay(3000);
      await this.emulator.shell('am', 'force-stop', APP);
    }
    await this.launch();
    await this.emulator.see(what);
    await this.emulator.picture('files-at-home');
  }

  /** Goes on with files that are paused, on their page. */
  async goesOnWith(names) {
    const { emulator } = this;
    await emulator.tapTo(/^파일 \d+개/, word(`재개, ${names[0]}`));
    for (const name of names) await emulator.tap(word(`재개, ${name}`));
    await emulator.picture('files');
  }

  /** The phone leaves the Wi-Fi, and does so only a moment after it is told to. */
  async leavesWifi() {
    await this.emulator.network(false, ['wifi']);
    await until('mobile data alone', async () => (await this.emulator.way()) === 'CELLULAR');
    await delay(2000);
  }

  /** Without Wi-Fi a file waits for a word, and comes after it. */
  async takesOverMobileData(name) {
    const { emulator } = this;
    await this.launch();
    await emulator.see('모바일 데이터로 받을까요?', { seconds: 60 });
    await emulator.see(name);
    await emulator.picture('mobile-data');
    await emulator.tap(word('받기'));
  }

  /** What the app has put into the folder that every other app sees. */
  async landed(name, folder) {
    await this.emulator.adb('pull', `/sdcard/Download/Coy/${name}`, folder);
    return join(folder, name);
  }

  /** Says something about the files that lie in the field of the conversation. */
  async saysOfFiles(names, text, answer) {
    const { emulator } = this;
    // From the first screen, wherever the app was.
    await emulator.shell('am', 'force-stop', APP);
    await this.launch();
    await emulator.tap(/숫자 세기|하나부터/);
    for (const name of names) await emulator.see(name);
    await emulator.type(text);
    await emulator.picture('message-with-files');
    await emulator.tap(word('보내기'));
    await emulator.see(drawn(answer));
    this.said.push(answer);
  }

  /** The phone has the Wi-Fi again, over which files come without a question. */
  async backOnWifi() {
    await this.emulator.network(true, ['wifi']);
    await until('the Wi-Fi again', async () => (await this.emulator.way()) === 'WIFI');
  }

  /**
   * Has the agent send a file. The hook asks about the tool, and then about the file as about one that is to be read. On its card in the
   * conversation the file has come by itself, and is opened from there.
   */
  async getsFromAgent(text, name, answer) {
    const { emulator } = this;
    await emulator.type(text);
    await emulator.tap(word('보내기'));
    await emulator.see(word('거부'));
    await emulator.see(name);
    await emulator.picture('asks-to-send');
    await emulator.tap(word('허용'));
    await emulator.see(/\bread\b/);
    await emulator.tap(word('허용'));
    await emulator.see(drawn(answer));
    this.said.push(answer);
    await emulator.see(/휴대폰으로 보내기.*이 휴대폰/);
    await emulator.see(/받음/);
    await emulator.see(word('파일 열기'));
    await emulator.picture('sent-by-the-agent');
  }

  /** The app is thrown out of the memory, started again, and has the conversation. */
  async readsAll() {
    const { emulator } = this;
    await emulator.shell('am', 'force-stop', APP);
    await this.launch();
    await emulator.tap(/숫자 세기|하나부터/);
    await emulator.see(drawn(this.said.at(-1)));
    await emulator.picture('read-again');
    // What was said before has left the screen by then, and is there for whoever reads further up.
    for (const answer of this.said.slice(0, -1).reverse()) {
      for (let swipes = 0; ; swipes += 1) {
        const there = await emulator.see(drawn(answer), { seconds: 3 }).catch((error) => {
          if (swipes === 5 || emulator.lost) throw error;
        });
        if (there) break;
        await emulator.shell('input', 'swipe', '540', '800', '540', '1900', '400');
      }
    }
  }

  async refused() {
    const { words } = await this.emulator.see(/에서 이 휴대폰을 제거했습니다/);
    await this.emulator.picture('removed');
    return words;
  }

  /**
   * The app renews itself. An older one that can be told where the releases are, a debug build, is installed by hand and connected with the
   * core, and finds the newer one. The person presses, gives Android's leave to install, and presses once more when the download has broken
   * off. Then Android has the newer one, which has all that the older one had.
   */
  async renews({ older, releases, core, to }) {
    const { emulator } = this;
    const name = `${APP}.debug`;
    const version = async () => /versionName=(\S+)/.exec(await emulator.shell('dumpsys', 'package', name))?.[1];
    const { core: told, endpoints } = core.discovery;
    await emulator.adb('install', '-r', '-g', older);
    await emulator.shell('cmd', 'locale', 'set-app-locales', name, '--locales', 'ko');
    for (const port of [releases.port, told.rpc.port]) await emulator.adb('reverse', `tcp:${port}`, `tcp:${port}`);
    const door = ['am', 'start', '-W', '-n', `${name}/${APP}.dev.DevActivity`, '--es', 'releases', releases.list];
    const way = [
      '--ei',
      'port',
      `${told.rpc.port}`,
      '--es',
      'token',
      endpoints.session.token,
      '--es',
      'version',
      told.version,
    ];
    await emulator.shell(...door, ...way);
    await emulator.see('새 버전이 나왔습니다', { seconds: 60 });
    await emulator.picture('newer-version');
    await emulator.tapTo('새 버전이 나왔습니다', `새 버전 ${to}`);
    await emulator.tapTo(word('업데이트'), /앱을 설치할 권한이 필요합니다/);
    await emulator.picture('leave-to-install');
    await emulator.tapTo(word('휴대폰 설정 열기'), 'Allow from this source');
    await emulator.tap('Allow from this source');
    await emulator.picture('leave-given');
    await emulator.shell('input', 'keyevent', 'BACK');
    // It goes on by itself from here, as far as the network lets it.
    await emulator.see(/다운로드가 중단되었습니다/, { seconds: 60 });
    await emulator.picture('download-broke-off');
    await emulator.tap(word('다시 시도'));
    let questions = 0;
    await until(
      `version ${to} on the phone`,
      async () => {
        if ((await version()) === to) return true;
        // Android need not ask before an app that renews itself. Where it does, the person says yes.
        const asks = (await emulator.look().catch(() => [])).find(
          (node) => node.text === 'Update' && !node.app.startsWith(APP)
        );
        if (!asks) return false;
        questions += 1;
        await emulator.picture('android-asks');
        await emulator.tap(word('Update'), { where: (node) => !node.app.startsWith(APP) });
        return false;
      },
      120_000
    );
    // Android has ended the app with its older version. What is left of it is the way back.
    await emulator.shell('cmd', 'statusbar', 'expand-notifications');
    await emulator.see(`${to} 버전으로 업데이트됨`);
    await emulator.picture('renewed');
    await emulator.tap(`${to} 버전으로 업데이트됨`);
    await emulator.see(/숫자 세기|하나부터/, { seconds: 60 });
    await emulator.picture('renewed-app');
    await emulator.adb('uninstall', name);
    return questions;
  }

  picture(name) {
    return this.emulator.picture(name);
  }

  close() {
    return this.emulator.close();
  }
}
