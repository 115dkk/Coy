import { DATA_FOLDER } from '../../brand.mjs';
// Where the daemon crash captures live.
import os from 'node:os';
import path from 'node:path';

const CAPTURE_DIR_NAME = 'daemon-crash';

export function daemonDataDir(env = process.env) {
  return env.COY_DATA_DIR
    ? path.resolve(env.COY_DATA_DIR)
    : path.join(env.COY_HOME || path.join(os.homedir(), DATA_FOLDER), 'data');
}

export function daemonCrashCaptureDir({ dataDir = null, env = process.env } = {}) {
  const base = dataDir ? path.resolve(dataDir) : daemonDataDir(env);
  return path.join(base, CAPTURE_DIR_NAME);
}
