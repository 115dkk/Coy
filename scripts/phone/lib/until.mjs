import { setTimeout as delay } from 'node:timers/promises';

/** Something that has not come by now hangs: it fails with a message instead of waiting. */
export const HANG_MS = 60_000;

/** Reads until something is there. */
export async function until(what, read, ms = HANG_MS) {
  for (const end = Date.now() + ms; Date.now() < end; await delay(100)) {
    const found = await read();
    if (found) return found;
  }
  throw new Error(`${what} did not come within ${ms / 1000} s`);
}
