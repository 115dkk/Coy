#!/usr/bin/env node
// --write starts a contract, never refreshes an installed app's record. --check reads every number the gateway serves.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { compareSchema } from './compare.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (path) => readFileSync(path, 'utf8');
const json = (path) => JSON.parse(read(path));
const sorted = (obj) =>
  Object.fromEntries(
    Object.keys(obj)
      .sort()
      .map((key) => [key, obj[key]])
  );

export function inventory(source) {
  const list = (key) => {
    const body = source.match(new RegExp(`const ${key}: [^=]+= &\\[([^;]*)\\];`))?.[1];
    if (!body) throw new Error(`cannot read ${key} in connection.rs`);
    return JSON.parse(`[${body.trim().replace(/,$/, '')}]`).sort();
  };
  return {
    methods: list('METHODS'),
    optional: list('OPTIONAL_METHODS'),
    notifications: list('NOTIFICATIONS'),
    requests: list('REQUESTS'),
    errors: list('ERRORS'),
  };
}

// Keep the complete parameter schemas, but distinguish what a phone actually writes from what a host merely
// permits. The scripted peer checks outgoing frames against this list, including the implicit calls of the engine.
const { fields, optionalFields } = json(join(root, 'scripts/phone/sends.json'));

// No descriptions, defaults or titles. Never strip a *property* called e.g. `title`.
function clean(schema) {
  if (typeof schema === 'boolean') return schema;
  const out = {};
  for (const [key, value] of Object.entries(schema)) {
    if (['description', 'title', 'default', '$schema', 'definitions', 'examples'].includes(key)) continue;
    if (key === 'properties')
      out[key] = sorted(Object.fromEntries(Object.entries(value).map(([k, v]) => [k, clean(v)])));
    else if (['anyOf', 'oneOf', 'allOf'].includes(key)) out[key] = value.map(clean);
    else if (['items', 'additionalProperties'].includes(key)) out[key] = clean(value);
    else if (['enum', 'required', 'type'].includes(key) && Array.isArray(value)) out[key] = [...value].sort();
    else out[key] = value;
  }
  return out.allOf?.length === 1 && Object.keys(out).length === 1 ? out.allOf[0] : sorted(out);
}

export function project(load, use) {
  const client = load('client_methods');
  const requests = load('server_request_methods');
  const notifications = load('server_notification');
  const table = load('method_table');
  const errors = load('error_data');
  const init = load('initialize');
  const initialized = load('client_notification').oneOf.find((arm) =>
    arm.properties.method.enum.includes('initialized')
  );
  const definitions = {};
  const send = {};
  const receive = {};
  const relay = [];
  const sent = { answer: fields.answer.slice().sort() };
  function add(doc, schema) {
    const seen = new Set();
    function close(node) {
      if (!node || typeof node !== 'object') return;
      if (node.$ref) {
        const key = node.$ref.split('/').at(-1);
        if (seen.has(key)) return;
        seen.add(key);
        const next = clean(doc.definitions[key]);
        if (Object.hasOwn(definitions, key) && !isDeepStrictEqual(definitions[key], next))
          throw new Error(`inconsistent schemas for ${key}`);
        definitions[key] = next;
        close(next);
      }
      for (const value of Object.values(node)) close(value);
    }
    const value = clean(schema);
    close(value);
    return value;
  }
  if (initialized) send['notification initialized'] = add(load('client_notification'), initialized);
  for (const method of [...use.methods, ...use.optional]) {
    const call = client.methods[method];
    if (!call) continue;
    if (table.clientMethods.some((row) => row.method === method && row.origins.includes('relay'))) relay.push(method);
    send[`params ${method}`] = add(client, call.params);
    receive[`result ${method}`] = add(client, call.result);
    if (method === 'initialize') {
      const response = add(init, init);
      if (!isDeepStrictEqual(response, definitions.InitializeResponse))
        throw new Error('initialize.json disagrees with the initialize result');
    }
    sent[method] = fields[method]?.slice().sort() ?? [];
  }
  for (const method of use.requests) {
    const request = requests.methods[method];
    if (!request) continue;
    send[`answer ${method}`] = add(requests, request.result);
    receive[`request ${method}`] = add(requests, request.params);
  }
  for (const method of use.notifications) {
    const arm = notifications.oneOf.find((arm) => arm.properties.method.enum.includes(method));
    if (arm) receive[`notification ${method}`] = add(notifications, arm.properties.params ?? true);
  }
  const oneOf = errors.oneOf.filter((v) => use.errors.includes(v.properties.reason.enum[0]));
  receive.error = add(errors, { oneOf });
  return {
    definitions: sorted(definitions),
    receive: sorted(receive),
    relay: relay.sort(),
    send: sorted(send),
    sent: sorted(sent),
    use,
  };
}

export function compare(record, today, current, opens = {}, fallback = optionalFields) {
  const changes = [];
  const report = (ok, message) => changes.push({ ok, message });
  for (const direction of ['send', 'receive']) {
    for (const [path, schema] of Object.entries(record[direction])) {
      if (!Object.hasOwn(today[direction], path)) {
        report(false, `${path}: no longer in the host protocol`);
        continue;
      }
      changes.push(
        ...compareSchema(schema, today[direction][path], {
          path,
          send: direction === 'send',
          oldDefs: record.definitions,
          newDefs: today.definitions,
          open: (name) => !!opens[`${path}:${name ?? 'root'}`],
        })
      );
    }
  }
  for (const method of record.use.methods) {
    if (!today.relay.includes(method)) report(false, `${method}: no longer open to the Relay origin`);
  }
  // A newer phone names the newest number. Hosts serving older numbers still owe their *readers* compatibility,
  // but those older hosts won't let this newer phone in.
  if (current) {
    for (const [method, keys] of Object.entries(current.sent)) {
      const optional = current.use.optional.includes(method);
      if (!Object.hasOwn(record.sent, method))
        report(optional, `${method}: new phone call${optional ? ' with a fallback' : ' without a fallback'}`);
      else {
        if (!optional && record.use.optional.includes(method))
          report(false, `${method}: the phone now requires this call`);
        for (const key of keys)
          if (!record.sent[method].includes(key))
            report(!!fallback[method]?.includes(key), `${method} → ${key}: newly sent by the phone`);
      }
    }
  }
  return changes;
}

export function run(mode, base = root, log = console.log) {
  if (!['--check', '--write'].includes(mode))
    throw new Error('usage: node scripts/phone/contract.mjs --check | --write');
  const crates = join(base, 'native/core/crates');
  const folder = join(base, 'native/phone/contract');
  const numbers = read(join(crates, 'mixdog-reach-wire/src/contract.rs'));
  const number = (key) => Number(numbers.match(new RegExp(`pub const ${key}: u32 = (\\d+);`))?.[1]);
  const latest = number('CONTRACT');
  const oldest = number('OLDEST_SERVED');
  if (!(oldest >= 1 && latest >= oldest)) throw new Error('invalid phone contract range');
  const use = inventory(read(join(base, 'native/phone/crates/coy-phone-core/src/connection.rs')));
  const schemas = {};
  const load = (key) => (schemas[key] ??= json(join(crates, 'mixdog-app-protocol/schema', `${key}.json`)));
  const current = project(load, use);
  const file = (v) => join(folder, `v${v}.json`);
  const failures = [];
  for (const method of use.methods)
    if (!current.relay.includes(method)) failures.push(`${method}: missing or closed to the Relay origin`);
  for (const method of use.optional) if (!current.sent[method]) failures.push(`${method}: absent from client_methods`);
  for (const method of use.requests)
    if (!current.receive[`request ${method}`]) failures.push(`missing server request ${method}`);
  for (const method of use.notifications)
    if (!current.receive[`notification ${method}`]) failures.push(`missing notification ${method}`);
  if (current.receive.error.oneOf.length !== use.errors.length) failures.push('missing error reason');
  if (!current.send['notification initialized']) failures.push('missing initialized notification');
  const creating = mode === '--write' && !existsSync(file(latest));
  for (let v = oldest; v <= latest; v++) {
    if (creating && v === latest) continue;
    if (!existsSync(file(v))) {
      failures.push(`missing v${v}.json; record a new number with --write`);
      continue;
    }
    const record = json(file(v));
    const opens = json(join(base, 'scripts/phone/readers.json'))[`v${v}`] ?? {};
    // Keep checking calls the current phone has stopped making.
    for (const { ok, message } of compare(record, project(load, record.use), v === latest ? current : null, opens)) {
      if (ok) log(`v${v} compatible: ${message}`);
      else failures.push(`v${v} broken: ${message}`);
    }
    if (mode === '--write' && v === latest && !isDeepStrictEqual(record, current))
      failures.push(`v${v}.json already exists; do not overwrite an installed phone's record`);
  }
  if (failures.length)
    throw new Error(
      `${failures.join('\n')}\nKeep the protocol compatible, or raise CONTRACT (and OLDEST_SERVED when the host cannot serve the old phone) and record v${latest + 1}.json beside the old record with --write.`
    );
  if (creating) {
    mkdirSync(folder, { recursive: true });
    const formatted = execFileSync(
      process.execPath,
      [join(root, 'node_modules/@biomejs/biome/bin/biome'), 'format', '--stdin-file-path=scripts/phone/contract.json'],
      { input: JSON.stringify(current), maxBuffer: 8 * 1024 * 1024 }
    );
    writeFileSync(file(latest), formatted, { flag: 'wx' });
  }
  log(`phone contract v${oldest}..v${latest} ${creating ? 'recorded' : 'checked'}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    run(process.argv[2]);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
