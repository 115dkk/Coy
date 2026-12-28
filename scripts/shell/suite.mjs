import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const here = dirname(fileURLToPath(import.meta.url));
const windows = process.platform === 'win32';
const system = windows && join(process.env.SystemRoot, 'System32');
const answers = join(here, 'cases', 'expected.json');
const read = (file) => readFileSync(file, 'utf8').replaceAll('\r\n', '\n');
const save = (file, data) => writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`);

export function options(args) {
  const { values } = parseArgs({
    args,
    options: {
      shell: { type: 'string', multiple: true },
      reference: { type: 'string' },
      json: { type: 'string' },
      record: { type: 'boolean' },
    },
  });
  if (values.record) {
    if (process.platform !== 'linux' || Object.keys(values).length !== 1) throw Error('Use --record alone on Linux');
    return { record: true, shells: [{ name: 'bash', exe: '/bin/bash', folders: [] }] };
  }
  if (!values.shell) throw Error('Usage: --shell [?]name=executable[,folder...] [--reference name] [--json file]');
  const names = new Set();
  const shells = values.shell.map((spec) => {
    const match = /^(\??)([\w.-]+)=(.+)$/.exec(spec);
    if (!match) throw Error(`Invalid --shell ${spec}`);
    const [, optional, name, paths] = match;
    const [exe, ...folders] = paths.split(',');
    if (!exe || folders.includes('') || names.has(name)) throw Error(`Empty path or duplicate shell: ${spec}`);
    names.add(name);
    return { name, optional: !!optional, exe: resolve(exe), folders: folders.map((path) => resolve(path)) };
  });
  if (values.reference !== undefined && !names.has(values.reference)) throw Error('Unknown --reference');
  return { shells, reference: values.reference, json: values.json };
}

function environment({ exe, folders }, root) {
  const env = {
    HOME: root,
    TMPDIR: root,
    TEMP: root,
    TMP: root,
    LC_ALL: 'C.UTF-8',
    TZ: 'UTC',
    GIT_CONFIG_NOSYSTEM: '1',
  };
  const path = [dirname(exe), ...folders];
  if (windows) {
    const { SystemRoot } = process.env;
    Object.assign(env, {
      SystemRoot,
      WINDIR: SystemRoot,
      USERPROFILE: root,
      ComSpec: join(system, 'cmd.exe'),
      PATHEXT: '.COM;.EXE;.BAT;.CMD',
    });
    path.push(dirname(process.execPath), system, SystemRoot, join(system, 'WindowsPowerShell', 'v1.0'));
  } else path.push('/usr/bin', '/bin');
  return { ...env, PATH: [...new Set(path)].join(delimiter) };
}

async function fresh(shell, run) {
  const root = mkdtempSync(join(tmpdir(), 'Coy 한글 '));
  const cwd = join(root, 'work');
  try {
    mkdirSync(cwd);
    return await run({ cwd, env: environment(shell, root) }, root);
  } finally {
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

// A shell can leave pipes open in another process. Don't wait for EOF forever, even after killing the shell.
function execute(exe, args, context, input = '') {
  return new Promise((done) => {
    const child = spawn(exe, args, { ...context, detached: !windows, windowsHide: true });
    const stdout = [];
    const stderr = [];
    let size = 0;
    let stopped;
    const timer = setTimeout(() => stop('timeout after 25 s'), 25000);
    function stop(reason) {
      if (stopped) return;
      stopped = reason;
      if (child.pid && windows && child.exitCode === null) {
        spawnSync(join(system, 'taskkill.exe'), ['/F', '/T', '/PID', String(child.pid)], {
          timeout: 3000,
          stdio: 'ignore',
        });
      }
      child.kill('SIGKILL');
      child.stdout.destroy();
      child.stderr.destroy();
      child.stdin.destroy();
    }
    for (const [stream, chunks] of [
      [child.stdout, stdout],
      [child.stderr, stderr],
    ]) {
      stream.on('data', (bytes) => {
        size += bytes.length;
        if (size > 8 * 1024 * 1024) stop('output over 8 MiB');
        else chunks.push(bytes);
      });
    }
    child.stdin.on('error', () => {}); // A shell can reject the script before reading stdin.
    child.stdin.end(input);
    child.on('error', (error) => {
      stopped = error.message;
    });
    child.on('close', (code, signal) => {
      clearTimeout(timer);
      if (!windows && child.pid) {
        try {
          process.kill(-child.pid, 'SIGKILL');
        } catch (error) {
          if (error.code !== 'ESRCH') throw error;
        }
      }
      // A diagnostic containing the per-run path isn't evidence of a flaky shell.
      const root = dirname(context.cwd);
      const forward = root.replaceAll('\\', '/');
      const posix = forward.replace(/^([a-z]):/i, (_, drive) => `/${drive.toLowerCase()}`);
      const text = (chunks) =>
        Buffer.concat(chunks)
          .toString()
          .replaceAll('\r\n', '\n')
          .replaceAll(root, '$WORK')
          .replaceAll(forward, '$WORK')
          .replaceAll(posix, '$WORK');
      done({ status: stopped ?? signal ?? code, stdout: text(stdout), stderr: text(stderr) });
    });
  });
}

function scripts(folder) {
  return readdirSync(join(here, folder))
    .filter((name) => name.endsWith('.sh') && name !== 'lib.sh')
    .sort();
}

function attempt(shell, id) {
  return fresh(shell, (context, root) => {
    writeFileSync(join(root, 'main.sh'), read(join(here, `${id}.sh`)));
    let input = '';
    if (id.startsWith('windows/')) {
      writeFileSync(join(root, 'lib.sh'), read(join(here, 'windows', 'lib.sh')));
      writeFileSync(
        join(root, 'argv.cjs'),
        'console.log(JSON.stringify(process.argv.slice(2))); process.exitCode = 37;\n'
      );
      if (id === 'windows/hook')
        input = JSON.stringify({ tool_name: 'Bash', tool_input: { command: 'echo 안녕' }, cwd: 'C:\\한글 폴더' });
    }
    return execute(shell.exe, ['../main.sh'], context, input);
  });
}

export function difference(wanted, got) {
  if (wanted.status !== got.status && (typeof got.status !== 'number' || typeof wanted.status !== 'number')) {
    return `exit: wanted ${wanted.status}, got ${got.status}`;
  }
  // On Windows the missing success marker says less than the assertion that stopped the script.
  const fields = wanted.stdout === 'ok\n' && got.stderr ? ['stderr', 'stdout'] : ['stdout', 'stderr'];
  for (const field of fields) {
    if (wanted[field] === got[field]) continue;
    const a = wanted[field].split('\n');
    const b = got[field].split('\n');
    let i = 0;
    while (a[i] === b[i]) i++;
    const left = a[i] ?? '';
    const right = b[i] ?? '';
    let column = 0;
    while (column < left.length && left[column] === right[column]) column++;
    const start = Math.max(0, column - 60);
    const show = (s) => (s === undefined ? '<end>' : JSON.stringify(s.slice(start, start + 100)));
    return `${field}:${i + 1} wanted ${show(a[i])}, got ${show(b[i])}`;
  }
  return wanted.status === got.status ? '' : `exit: wanted ${wanted.status}, got ${got.status}`;
}

export function compare(id, expected, runs, known) {
  const changed = difference(...runs);
  const detail = changed || difference(expected, runs[0]);
  const result = changed ? 'flaky' : detail ? 'failed' : 'passed';
  const reason = known?.[id];
  return { id, result, detail, known: typeof reason === 'string' && reason.trim() ? reason : undefined, runs };
}

export function fails(reports) {
  return reports.some(({ optional, cases }) => !optional && cases.some((c) => c.result !== 'passed' && !c.known));
}

export function table(reports, reference) {
  const baseline = reports.find((r) => r.name === reference);
  const lines = ['shell\tpassed\tfailed\tflaky\tskipped'];
  for (const { name, optional, cases, skipped } of reports) {
    const counts = ['passed', 'failed', 'flaky'].map((result) => cases.filter((c) => c.result === result).length);
    lines.push([`${optional ? '?' : ''}${name}`, ...counts, skipped.length].join('\t'));
  }
  for (const report of reports) {
    for (const c of report.cases) {
      if (c.result === 'passed' && !c.known) continue;
      const other = baseline && report !== baseline && baseline.cases.find(({ id }) => id === c.id);
      const tag = other ? ` (${reference}: ${other.result})` : '';
      const reason = c.known ? ` [${c.result === 'passed' ? 'now passes' : 'known'}: ${c.known}]` : '';
      lines.push(`${report.name} ${c.result} ${c.id}${tag}: ${c.detail}${reason}`);
    }
  }
  return lines.join('\n');
}

async function twice(shell, id) {
  return [await attempt(shell, id), await attempt(shell, id)];
}

async function record(ids, bash) {
  const previous = existsSync(answers) ? JSON.parse(read(answers)) : {};
  const data = {};
  for (const id of ids) {
    const [first, second] = await twice(bash, id);
    const changed = difference(first, second);
    if (changed || typeof first.status !== 'number' || first.status === 127)
      throw Error(`${id}: ${changed || first.status}`);
    data[id] = { ...first, linuxOnly: previous[id]?.linuxOnly };
  }
  save(answers, data);
  console.log(`Recorded ${ids.length} cases with ${bash.exe}`);
}

async function timings(shell) {
  return fresh(shell, async (context) => {
    const measure = async (command, output = '') => {
      const start = performance.now();
      const result = await execute(shell.exe, ['-c', command], context);
      const elapsed = performance.now() - start;
      if (result.status !== 0 || result.stdout !== output || result.stderr)
        throw Error(`exit ${result.status}: ${result.stderr || 'unexpected output'}`);
      return elapsed;
    };
    const times = [];
    for (let i = 0; i < 40; i++) times.push(await measure(':'));
    times.sort((a, b) => a - b);
    const round = (ms) => Number(ms.toFixed(2));
    const result = { startMs: round((times[19] + times[20]) / 2) };
    // An explicit path rules out a builtin. Count the output so a skipped loop can't win.
    const cat = context.env.PATH.split(delimiter)
      .map((dir) => join(dir, windows ? 'cat.exe' : 'cat'))
      .find(existsSync);
    if (!cat) return { ...result, error: 'No external cat on PATH' };
    context.env.COY_CAT = cat.replaceAll('\\', '/');
    writeFileSync(join(context.cwd, 'line'), 'x\n');
    for (const [key, count, stages] of [
      ['externalMs', 200, 1],
      ['pipelineMs', 50, 5],
    ]) {
      const pipeline = `"$COY_CAT" line${' | "$COY_CAT"'.repeat(stages - 1)}`;
      const command = `i=0; while [ "$i" -lt ${count} ]; do ${pipeline} || exit 1; i=$((i+1)); done`;
      try {
        result[key] = round(await measure(command, 'x\n'.repeat(count)));
      } catch (error) {
        result[key] = error.message;
      }
    }
    return result;
  });
}

const powershell = windows && join(system, 'WindowsPowerShell', 'v1.0', 'powershell.exe');
const probe = (...args) => [
  '-NoProfile',
  '-NonInteractive',
  '-ExecutionPolicy',
  'Bypass',
  '-File',
  join(here, 'probe.ps1'),
  ...args,
];

function buildProbe() {
  const folder = mkdtempSync(join(tmpdir(), 'probe-'));
  const dll = join(folder, 'probe.dll');
  const built = spawnSync(powershell, probe('build', 'none', dll), { cwd: folder, encoding: 'utf8', timeout: 120000 });
  // The cases say enough without it.
  return built.status === 0 ? { dll } : { error: `The probe was not built: ${built.stderr || built.error}` };
}

async function probes(shell, { dll, error }) {
  if (error) return { error };
  const observations = {};
  for (const mode of ['alone', 'job', 'break', 'cp949']) {
    observations[mode] = await fresh(shell, async (context) => {
      const result = await execute(powershell, probe(mode, shell.exe, dll), context);
      // AllocConsole may replace PowerShell's inherited output handles. Read the report from disk.
      const file = join(context.cwd, 'result');
      return result.status === 0 && existsSync(file)
        ? read(file)
        : `probe error (exit ${result.status}): ${result.stderr.trim()}`;
    });
  }
  return observations;
}

async function main({ shells, reference, json, record: recording }) {
  const ids = scripts('cases').map((file) => `cases/${file.slice(0, -3)}`);
  if (recording) return record(ids, shells[0]);
  const expected = JSON.parse(read(answers));
  const known = JSON.parse(read(join(here, 'known.json')));
  if (windows) {
    for (const file of scripts('windows')) {
      const id = `windows/${file.slice(0, -3)}`;
      ids.push(id);
      expected[id] = { status: id === 'windows/hook' ? 2 : 0, stdout: 'ok\n', stderr: '' };
    }
  }
  const built = windows && buildProbe();
  const reports = [];
  for (const shell of shells) {
    const cases = [];
    const skipped = [];
    for (const id of ids) {
      if (!expected[id]) throw Error(`No answer for ${id}; run --record`);
      if (windows && expected[id].linuxOnly) skipped.push({ id, reason: expected[id].linuxOnly });
      else cases.push(compare(id, expected[id], await twice(shell, id), known[shell.name]));
    }
    const timing = await timings(shell).catch((error) => ({ error: error.message }));
    const observations = windows ? await probes(shell, built) : undefined;
    reports.push({ ...shell, cases, skipped, timing, observations });
  }
  console.log(table(reports, reference));
  for (const { name, timing, observations } of reports) {
    console.log(name, JSON.stringify(timing));
    if (observations) console.log(name, JSON.stringify(observations));
  }
  if (json) save(json, { reference, reports });
  if (fails(reports)) process.exitCode = 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url))
  await main(options(process.argv.slice(2)));
