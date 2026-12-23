// What a script finds around it, made from the few things the engine hands over. The value of this file is a function that
// puts it all on the global object. What it uses of the language is taken here, before the script can change it.
((ask, enter, say, spent, isDeep, explain, total, args) => {
  'use strict';
  const { isArray } = Array;
  const { stringify } = JSON;
  const { defineProperty } = Object;
  const { apply, construct } = Reflect;
  const RealError = Error;
  const settled = Promise.all.bind(Promise);
  // The most items of one parallel() or pipeline(), and of a list or text made in one call.
  const MOST = 4096;
  const LONGEST = 1_000_000;
  const DEEPEST = 100;

  const text = (value) => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return `${value.name}: ${value.message}`;
    if (typeof value !== 'object' || value === null) return String(value);
    try {
      if (!isDeep(value, DEEPEST)) return stringify(value) ?? '[object]';
    } catch {}
    return '[object]';
  };
  const kind = (value) => {
    if (value === null) return 'null';
    if (isArray(value)) return 'an array';
    if (value instanceof Promise) return 'a promise';
    return typeof value === 'undefined' ? 'undefined' : `${typeof value === 'object' ? 'an' : 'a'} ${typeof value}`;
  };
  const log = (...parts) => {
    let all = '';
    for (let at = 0; at < parts.length; at++) all += (at ? ' ' : '') + text(parts[at]);
    say(all);
  };
  const listOf = (what, items) => {
    if (!isArray(items)) throw new TypeError(`${what} takes an array first, and this is ${kind(items)}`);
    if (items.length > MOST) throw new RangeError(`${what} takes at most ${MOST} items, and these are ${items.length}`);
  };
  // `run(item, index)` for each item, all at once. One that throws leaves null, and the log says why.
  const each = (what, items, run) => {
    const one = async (index) => {
      try {
        return await run(items[index], index);
      } catch (error) {
        say(`${what}: item ${index} is null, because it threw: ${explain(error)}`);
        return null;
      }
    };
    const results = [];
    for (let index = 0; index < items.length; index++) results[index] = one(index);
    return settled(results);
  };

  const parallel = async (thunks) => {
    listOf('parallel()', thunks);
    for (let index = 0; index < thunks.length; index++) {
      if (typeof thunks[index] !== 'function') {
        throw new TypeError(
          `parallel() takes functions, not ${thunks[index] instanceof Promise ? 'promises' : 'values'}: item ${index} is ${kind(thunks[index])}. ` +
            'Write parallel(items.map((item) => () => agent(...)))'
        );
      }
    }
    return each('parallel()', thunks, (thunk) => thunk());
  };

  const pipeline = async (items, ...stages) => {
    listOf('pipeline()', items);
    for (let at = 0; at < stages.length; at++) {
      if (typeof stages[at] !== 'function') throw new TypeError(`pipeline() takes a function for each stage, and stage ${at + 1} is ${kind(stages[at])}`);
    }
    return each('pipeline()', items, async (item, index) => {
      let value = item;
      for (let at = 0; at < stages.length; at++) value = await stages[at](value, item, index);
      return value;
    });
  };

  const give = (name, value) => defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: false });
  // The trace says where the script asked, for an error that comes when the call is long over.
  give('agent', async (prompt, opts) => ask(prompt, opts, new RealError().stack));
  give('parallel', parallel);
  give('pipeline', pipeline);
  give('phase', (title) => {
    if (typeof title !== 'string') throw new TypeError(`phase() takes a title, and this is ${kind(title)}`);
    enter(title);
  });
  give('log', log);
  give('console', { log, info: log, debug: log, warn: log, error: log });
  give('args', args);
  give(
    'budget',
    Object.freeze({
      total,
      spent: () => spent(),
      remaining: () => (total === null ? Infinity : Math.max(0, total - spent())),
    })
  );
  give('workflow', () => {
    throw new Error('workflow() is not available here: a script cannot start another one. Put its steps into this script');
  });

  // A run that starts again takes the answers it has, so everything else must come out as it did before.
  const again = 'because a run that starts again must decide as it did before';
  const RealDate = Date;
  const noClock = (what) => {
    throw new Error(`${what} is not available, ${again}. Hand a time over in args`);
  };
  function FixedDate(...parts) {
    if (!new.target) noClock('Date()');
    if (parts.length === 0) noClock('new Date() without a time');
    return construct(RealDate, parts, new.target);
  }
  FixedDate.prototype = RealDate.prototype;
  defineProperty(FixedDate, 'name', { value: 'Date' });
  defineProperty(RealDate.prototype, 'constructor', { value: FixedDate, writable: true, configurable: true });
  FixedDate.now = () => noClock('Date.now()');
  FixedDate.parse = RealDate.parse;
  FixedDate.UTC = RealDate.UTC;
  give('Date', FixedDate);
  Math.random = () => {
    throw new Error(`Math.random() is not available, ${again}. Vary by the index of the item, or hand a seed over in args`);
  };
  // When the engine collects garbage is no business of a script either.
  for (const name of ['eval', 'Function', 'WeakRef', 'FinalizationRegistry']) delete globalThis[name];

  // Calls that recurse, or allocate, in native code as far as they are told to. Unbounded they would end the script's process;
  // the mistakes a model makes with them are told where they are made, and can be caught. `bad` says what is wrong with the
  // arguments.
  const bound = (of, name, bad) => {
    const real = of[name];
    const bounded = {
      [name](...given) {
        const why = bad(this, ...given);
        if (why) throw new RangeError(`${name}() ${why}`);
        return apply(real, this, given);
      },
    }[name];
    defineProperty(of, name, { value: bounded, writable: true, configurable: true, enumerable: false });
  };
  const tooLong = (length) => length > LONGEST && `would make more than ${LONGEST} items`;
  const tooDeep = (value) => typeof value === 'object' && value !== null && isDeep(value, DEEPEST) && `was given a value that nests deeper than ${DEEPEST} levels, or holds itself`;
  const tooMuch = (length) => length > LONGEST * 10 && `would make a text of more than ${LONGEST * 10} characters`;
  // The engine counts each repetition as one of a loop, and a script cannot catch what ends a loop.
  const tooOften = (count) => count > LONGEST && `would repeat a text more than ${LONGEST} times`;
  bound(String.prototype, 'repeat', (self, count) => tooMuch(String(self).length * count) || tooOften(count));
  bound(String.prototype, 'padStart', (_, length) => tooMuch(length));
  bound(String.prototype, 'padEnd', (_, length) => tooMuch(length));
  bound(Array, 'from', (_, items) => tooLong(items?.length));
  bound(Array.prototype, 'fill', (self) => tooLong(self?.length));
  bound(Array.prototype, 'join', (self) => tooLong(self?.length));
  bound(Array.prototype, 'flat', (self) => tooDeep(self));
  bound(JSON, 'stringify', (_, value) => tooDeep(value));
});
