// The add-on for the browsers that a person uses anyway (docs/adr/0056), as a folder for Chrome and Edge and one for Firefox. The core has them
// beside it in a bundle, and copies the one that is switched on to a folder that stays the same from version to version.
//   node scripts/browser-extension/pack.mjs --out <dir> [--version <version>] [--zip]
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { crc32 } from 'node:zlib';

const at = (path) => new URL(`../../${path}`, import.meta.url);
const read = (path) => readFileSync(at(path), 'utf8');
const ids = JSON.parse(read('native/core/crates/mixdog-app-protocol-host/src/v2/browser_link_ids.json'));
/** Gives the folder in Chrome and Edge the id that the core knows (browser_link_ids.json). A store gives its own. */
const key =
  'MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA77O+83qdWUcBpb1XS5pEipVMOmNwc8ogJphk35mE33NAryPthSp+dDyCRRFDLWnophJmOk+YUd76bbQ15zpBmqjnjWdo2BiIkSm8QDEMm2UpUoOjgMr6Z2oE6bQIsyN2xU67Vu+HAgLVg3BGoulPBkZxOmI4q097a2OQ/NeYJ7fQYCSnQ7Px6K4C5lrZmGGN8dfLpooShiYNbPCM1oOYTOcl6Dv71h4Ve/95W3wfA9m4hLge+VKc8gDGpe/Pf7TbY+dei1BjzE1FFCvOBTKA8hip/USdh6fSbZKuer0DBifzCxwW5YdaUjF4krYaazmiznjodbjCe8SVM2imd6zxlQIDAQAB';

const ICONS = [16, 32, 48, 128];

function manifest(firefox, named) {
  // A browser takes numbers alone, and none of a rehearsal or a preview.
  const version = /^\d+\.\d+\.\d+/.exec(named)[0];
  const icons = Object.fromEntries(ICONS.map((size) => [size, `icons/${size}.png`]));
  const common = {
    manifest_version: 3,
    name: 'Coy',
    version,
    description: '__MSG_about__',
    default_locale: 'en',
    icons,
    action: { default_popup: 'popup.html', default_icon: icons },
    permissions: ['activeTab', 'scripting', 'nativeMessaging'],
  };
  const hosts = ['http://*/*', 'https://*/*'];
  // Chromium 105 keeps the worker alive for a native port, and 123 knows the colours of the popup. Edge has the same versions.
  if (!firefox)
    return {
      ...common,
      optional_host_permissions: hosts,
      // Whether the person is at a window that Coy has opened and may close.
      permissions: [...common.permissions, 'idle'],
      key,
      minimum_chrome_version: '123',
      background: { service_worker: 'background.js' },
    };
  // Firefox 140 is the first desktop release with built-in data collection consent.
  return {
    ...common,
    host_permissions: hosts,
    background: { scripts: ['background.js'] },
    browser_specific_settings: {
      gecko: {
        id: ids.firefox[0],
        strict_min_version: '140.0',
        data_collection_permissions: { required: ['browsingActivity', 'websiteContent', 'websiteActivity'] },
      },
    },
  };
}

// All names are ASCII. A fixed DOS date (1980-01-01) keeps the archive independent of the clock and the checkout.
function zip(files) {
  const entries = [],
    directory = [];
  let offset = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(33, 12);
    local.writeUInt32LE(crc32(data), 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(name.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50);
    central.writeUInt16LE(20, 4);
    local.copy(central, 6, 4);
    central.writeUInt32LE(offset, 42);
    entries.push(local, Buffer.from(name), data);
    directory.push(central, Buffer.from(name));
    offset += local.length + name.length + data.length;
  }
  const index = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50);
  end.writeUInt16LE(directory.length / 2, 8);
  end.writeUInt16LE(directory.length / 2, 10);
  end.writeUInt32LE(index.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...entries, index, end]);
}

export function pack(out, { version = JSON.parse(read('package.json')).version, zipped = false } = {}) {
  const source = (name) => read(`native/browser-extension/src/${name}`);
  const agent = read('native/page-agent/page-agent.js');
  const words = readdirSync(at('native/browser-extension/locales')).map((name) => {
    const said = Object.entries(JSON.parse(read(`native/browser-extension/locales/${name}`)));
    const messages = Object.fromEntries(said.map(([key, message]) => [key, { message }]));
    return [`_locales/${name.replace('.json', '')}/messages.json`, `${JSON.stringify(messages, null, 2)}\n`];
  });
  const pictures = ICONS.map((size) => [
    `icons/${size}.png`,
    readFileSync(at(`native/browser-extension/icons/${size}.png`)),
  ]);
  for (const browser of ['chrome', 'firefox']) {
    const files = {
      'manifest.json': `${JSON.stringify(manifest(browser === 'firefox', version), null, 2)}\n`,
      'background.js': source('background.js'),
      'popup.js': source('popup.js'),
      'popup.css': source('popup.css'),
      'popup.html': source('popup.html'),
      'act.js': `(() => {\nconst make = ${agent};\n${source('act.js')}\n})();\n`,
      ...Object.fromEntries([...words, ...pictures]),
    };
    for (const [name, data] of Object.entries(files)) {
      const file = join(out, browser, name);
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, data);
    }
    if (zipped) writeFileSync(join(out, `${browser}.zip`), zip(files));
  }
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: { out: { type: 'string' }, version: { type: 'string' }, zip: { type: 'boolean' } },
  });
  if (!values.out)
    throw new Error('Usage: node scripts/browser-extension/pack.mjs --out <dir> [--version <version>] [--zip]');
  pack(resolve(values.out), { version: values.version, zipped: values.zip });
}
