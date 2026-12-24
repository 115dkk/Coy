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
    // Nobody looks while the desktop goes.
    blind: () => delay(1500),
    // Somebody has it open while it goes, and lets go a second later.
    held: async () => {
      await delay(1000);
      await screen.ask('release');
      await delay(500);
    },
  };
  const result = {};
  const started = Date.now();
  for (let round = 1; round <= 16 && Date.now() - started < 11 * 60_000; round += 1) {
    for (const [way, look] of Object.entries(ways)) {
      const root = realpathSync(mkdtempSync(join(tmpdir(), 'coy-kill-trial-')));
      const staged = join(resolve(bundle), 'core', 'coyd');
      const core = await startCore({ staged, root, readyTimeoutMs: 60_000, extraEnv: screen.programs, clientName: 'lab' });
      await core.call('config/completeOnboarding', { payload: {} });
      await core.call('reach/pairing/start', { look: { theme: 'light', locale: 'ko', reducedMotion: true } });
      await until('the pairing screen', () => screen.covered());
      await delay(1000);
      if (way === 'held') await screen.ask('hold');
      process.kill(core.discovery.pid, 'SIGKILL');
      await core.client.close();
      let said = 'shows';
      try {
        await look();
        await delay(300);
        if (!(await shows(`${way}-${round}`))) {
          await delay(2000);
          said = (await shows(`${way}-${round}-later`)) ? 'late' : 'BLACK';
          if (said === 'BLACK') {
            await screen.ask('home');
            await delay(1000);
            said += (await shows(`${way}-${round}-asked`)) ? ', shows once asked' : ', also when asked';
            await screen.ask('bounce');
            await delay(1000);
            said += (await shows(`${way}-${round}-bounced`)) ? ', shows after a trip away and back' : ', also after a trip';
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

