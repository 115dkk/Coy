// Registers resolve.mjs (run with `node --import <tsx> --import <this file>`).
import { register } from 'node:module';

register('./resolve.mjs', import.meta.url);
