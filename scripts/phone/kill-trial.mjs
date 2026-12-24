// A trial, not to stay: how often the person's desktop stays black after the core was killed under the pairing screen, by how the lab looks.
import { mkdirSync, mkdtempSync, realpathSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { startCore } from '../rust-core/lib/core-session.mjs';
import { pcScreen } from './lib/pc-screen.mjs';
import { until } from './lib/until.mjs';

const say = (text) => console.log(`[${new Date().toISOString().slice(11, 23)}] ${text}`);

export async function killTrial({ bundle, evidence }) {
  mkdirSync(resolve(evidence), { recursive: true });
  const screen = await pcScreen(resolve(evidence)).open();
  const before = statSync(await screen.picture('before')).size;
  const shows = async (name) => statSync(await screen.picture(name)).size * 10 > before;
  const ways = {
    // As the lab does it: a look at once, and one every 100 ms.
    lab: () => until('the own desktop', async () => !(await screen.covered()), 15_000),
    // The same without a pause between two looks.
    busy: async () => {
      for (const end = Date.now() + 15_000; Date.now() < end; ) if (!(await screen.covered())) return;
      throw new Error('never');
    },
    // Nobody looks while the desktop goes.
    blind: () => delay(2000),
  };
  const result = {};
  const started = Date.now();
  for (let round = 1; round <= 10 && Date.now() - started < 11 * 60_000; round += 1) {
    for (const [way, look] of Object.entries(ways)) {
      const root = realpathSync(mkdtempSync(join(tmpdir(), 'coy-kill-trial-')));
      const staged = join(resolve(bundle), 'core', 'coyd');
      const core = await startCore({ staged, root, readyTimeoutMs: 60_000, extraEnv: screen.programs, clientName: 'lab' });
      await core.call('config/completeOnboarding', { payload: {} });
      await core.call('reach/pairing/start', { look: { theme: 'light', locale: 'ko', reducedMotion: true } });
      await until('the pairing screen', () => screen.covered());
      await delay(1000);
      process.kill(core.discovery.pid, 'SIGKILL');
      await core.client.close();
      let said = 'shows';
      try {
        await look();
        await delay(300);
        if (!(await shows(`${way}-${round}`))) {
          await delay(4000);
          said = (await shows(`${way}-${round}-later`)) ? 'late' : 'BLACK';
          if (said === 'BLACK') {
            await screen.ask('home');
            await delay(1000);
            said += (await shows(`${way}-${round}-asked`)) ? ', shows once asked' : ', also when asked';
          }
        }
      } catch (error) {
        said = `error: ${error.message}`;
      }
      result[way] ??= {};
      result[way][said] = (result[way][said] ?? 0) + 1;
      say(`${way} ${round}: ${said}`);
      rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
  say(JSON.stringify(result));
  await screen.close();
}

