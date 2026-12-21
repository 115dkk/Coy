'use strict';

/**
 * Canonical resolver for the Mixdog data dir.
 *
 * Resolution order:
 *   1. COY_DATA_DIR
 *   2. <COY_HOME|~/.coy>/data
 */

const path = require('node:path');
const { DATA_FOLDER } = require('./brand.mjs');
const os = require('node:os');

function mixdogHome() {
  return process.env.COY_HOME || path.join(os.homedir(), DATA_FOLDER);
}

function resolvePluginData() {
  return process.env.COY_DATA_DIR || path.join(mixdogHome(), 'data');
}

module.exports = { resolvePluginData };
