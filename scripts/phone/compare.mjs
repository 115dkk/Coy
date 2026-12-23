// Draft 7 as emitted by the protocol exporter. Compare at the use site: a definition can be both read and
// written, and an enum that one reader skips may be indispensable to another. Fail closed on unfamiliar constraints.
import { isDeepStrictEqual as equal } from 'node:util';

function resolve(schema, definitions) {
  let name;
  const seen = new Set();
  while (schema?.$ref || (schema?.allOf?.length === 1 && Object.keys(schema).length === 1)) {
    if (seen.has(schema)) throw new Error('circular schema alias');
    seen.add(schema);
    if (schema.$ref) {
      name = schema.$ref.split('/').at(-1);
      if (!Object.hasOwn(definitions, name)) throw new Error(`missing definition ${name}`);
      schema = definitions[name];
    } else schema = schema.allOf[0];
  }
  return { schema, name };
}

// Schemars spells a nullable reference as anyOf and a nullable primitive as a pair of types.
function nullable(schema) {
  if (schema.anyOf?.some((s) => s.type === 'null')) {
    const rest = schema.anyOf.filter((s) => s.type !== 'null');
    return rest.length === 1 ? rest[0] : { ...schema, anyOf: rest };
  }
  if (Array.isArray(schema.type) && schema.type.includes('null')) {
    const rest = schema.type.filter((t) => t !== 'null');
    return { ...schema, type: rest.length === 1 ? rest[0] : rest };
  }
}

function values(schema) {
  if (schema.enum) return schema.enum;
  if (schema.oneOf?.every((s) => s.enum)) return schema.oneOf.flatMap((s) => s.enum);
}

function tagOf(arms) {
  if (!arms?.length) return;
  return Object.keys(arms[0].properties ?? {}).find(
    (key) =>
      arms.every((arm) => arm.properties?.[key]?.enum?.length === 1 && arm.required?.includes(key)) &&
      new Set(arms.map((arm) => arm.properties[key].enum[0])).size === arms.length
  );
}

const bounds = {
  minimum: 1,
  exclusiveMinimum: 1,
  minItems: 1,
  minLength: 1,
  minProperties: 1,
  maximum: -1,
  exclusiveMaximum: -1,
  maxItems: -1,
  maxLength: -1,
  maxProperties: -1,
};
const handled = new Set([
  'type',
  'enum',
  'properties',
  'required',
  'items',
  'additionalProperties',
  'oneOf',
  'anyOf',
  ...Object.keys(bounds),
]);
const unique = (a, b) => new Set([...a, ...b]);
const top = (s) => s === true || (s !== false && !Object.keys(s).length);

export function compareSchema(before, after, { send, path, oldDefs = {}, newDefs = {}, open = () => false }) {
  const differences = [];
  const active = new Map();
  function visit(left, right, at, place) {
    const a = resolve(left, oldDefs);
    const b = resolve(right, newDefs);
    const old = a.schema;
    const now = b.schema;
    const site = a.name ?? place;
    const report = (ok, detail) => differences.push({ ok, message: `${at}: ${detail}` });
    if (top(old) || top(now) || old === false || now === false) {
      if (top(old) !== top(now) || (old === false) !== (now === false)) {
        const wider = top(now) || old === false;
        report(send === wider, wider ? 'accepted type widened' : 'accepted type narrowed');
      }
      return;
    }
    if (active.get(old)?.has(now)) return;
    if (!active.has(old)) active.set(old, new Set());
    active.get(old).add(now);
    try {
      const l = nullable(old);
      const r = nullable(now);
      if (l || r) {
        if (!l || !r) report(send === !!r, r ? 'now permits null' : 'no longer permits null');
        visit(l ?? old, r ?? now, at, site);
        return;
      }
      const was = values(old);
      const is = values(now);
      const types = (s, choices) =>
        [s.type ?? (choices?.every((v) => typeof v === 'string') ? 'string' : undefined)].flat();
      const from = types(old, was);
      const to = types(now, is);
      if (!equal(from, to)) {
        const [subset, superset] = send ? [from, to] : [to, from];
        report(
          subset.every((t) => superset.includes(t) || (t === 'integer' && superset.includes('number'))),
          `type changed from ${from} to ${to}`
        );
      }
      if (was || is) {
        if (!was || !is) report(send === !is, is ? 'restricted to an enum' : 'no longer restricted to an enum');
        else {
          for (const v of was) if (!is.includes(v)) report(!send, `enum value ${v} removed`);
          for (const v of is) if (!was.includes(v)) report(send || open(site), `enum value ${v} added`);
        }
      }
      for (const [key, direction] of Object.entries(bounds)) {
        if (old[key] === now[key]) continue;
        const tighter = now[key] !== undefined && (old[key] === undefined || direction * (now[key] - old[key]) > 0);
        report(send !== tighter, `${key} changed from ${old[key] ?? 'unbounded'} to ${now[key] ?? 'unbounded'}`);
      }
      for (const key of unique(Object.keys(old), Object.keys(now))) {
        if (!handled.has(key) && !equal(old[key], now[key]))
          report(false, `${key} changed from ${JSON.stringify(old[key])} to ${JSON.stringify(now[key])}`);
      }
      const fields = old.properties ?? {};
      const next = now.properties ?? {};
      const required = old.required ?? [];
      const needs = now.required ?? [];
      for (const key of unique([...Object.keys(fields), ...required], [...Object.keys(next), ...needs])) {
        const field = `${at} → ${key}`;
        if (Object.hasOwn(fields, key) && !Object.hasOwn(next, key)) report(false, `field ${key} removed`);
        else if (!Object.hasOwn(fields, key) && Object.hasOwn(next, key))
          report(!send || !needs.includes(key), `${needs.includes(key) ? 'required' : 'optional'} field ${key} added`);
        else {
          if (required.includes(key) !== needs.includes(key))
            report(
              send !== needs.includes(key),
              `${key} is ${needs.includes(key) ? 'now required' : 'no longer required'}`
            );
          if (Object.hasOwn(fields, key)) visit(fields[key], next[key], field);
        }
      }
      for (const [key, label] of [
        ['items', 'each item'],
        ['additionalProperties', 'other fields'],
      ]) {
        if (old[key] !== undefined || now[key] !== undefined)
          visit(old[key] ?? true, now[key] ?? true, `${at} → ${label}`);
      }
      for (const key of ['oneOf', 'anyOf']) {
        if (key === 'oneOf' && (was || is)) continue;
        const leftArms = old[key];
        const rightArms = now[key];
        if (!leftArms && !rightArms) continue;
        if (!leftArms || !rightArms) {
          report(false, `${key} shape changed`);
          continue;
        }
        const expand = (arms, defs) => arms.map((arm) => resolve(arm, defs).schema);
        const tag = tagOf(expand(leftArms, oldDefs));
        if (tag !== tagOf(expand(rightArms, newDefs))) {
          report(false, `${key} discriminator changed`);
          continue;
        }
        const index = (arms, defs) =>
          new Map(
            arms.map((arm) => {
              const s = resolve(arm, defs).schema;
              const name = tag ? s.properties[tag].enum[0] : s.required?.join(',') || s.type || arm.$ref;
              return [name, arm];
            })
          );
        const prev = index(leftArms, oldDefs);
        const current = index(rightArms, newDefs);
        if (prev.size !== leftArms.length || current.size !== rightArms.length) {
          report(false, `ambiguous ${key} alternatives`);
          continue;
        }
        for (const [variant, arm] of prev) {
          if (!current.has(variant)) report(!send, `variant ${variant} removed`);
          else visit(arm, current.get(variant), `${at} → ${tag ?? key} ${variant}`);
        }
        for (const variant of current.keys())
          if (!prev.has(variant)) report(send || (!!tag && open(site)), `variant ${variant} added`);
      }
    } finally {
      active.get(old).delete(now);
    }
  }
  visit(before, after, path);
  return differences;
}
