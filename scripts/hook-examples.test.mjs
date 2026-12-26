// The guards of docs/hooks.md: the page shows them as they are, and they all give the same answers.
// @test-input ../docs/hooks.md
// @test-input ../docs/examples/hooks/
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

const DOCS = join(import.meta.dirname, '..', 'docs');
const EXAMPLES = join(DOCS, 'examples', 'hooks');
const exe = process.platform === 'win32' ? '.exe' : '';

test('the page about hooks shows the examples word for word', () => {
  const page = readFileSync(join(DOCS, 'hooks.md'), 'utf8').replaceAll('\r\n', '\n');
  const shown = [...page.matchAll(/<!-- example: (\S+) -->\n+```\w+\n([\s\S]*?)```/g)];
  assert.deepEqual(
    shown.map(([, name]) => name),
    ['guard.go', 'guard.rs', 'guard.c']
  );
  for (const [, name, text] of shown) {
    assert.equal(text, readFileSync(join(EXAMPLES, name), 'utf8').replaceAll('\r\n', '\n'), name);
  }
});

// Go makes its library first and C needs one that is seldom there, so the compiled ones are run when they are asked for.
const COMPILED = process.env.COY_HOOK_EXAMPLES === 'all';

/** How to run each guard; `undefined` when it is not run here. */
function runnable(name, folder) {
  const source = join(EXAMPLES, name);
  const works = (command, ...args) => spawnSync(command, args, { stdio: 'ignore' }).status === 0;
  // Left out where there is no compiler. Where there is one the example has to build.
  const built = (command, ...args) => {
    if (!COMPILED || spawnSync(command, ['--help'], { stdio: 'ignore' }).error) return undefined;
    const program = join(folder, `${name.replace('.', '-')}${exe}`);
    const { status, stderr } = spawnSync(
      command,
      args.map((arg) => (arg === 'OUT' ? program : arg)),
      { encoding: 'utf8' }
    );
    assert.equal(status, 0, `${name} does not build: ${stderr}`);
    return [program];
  };
  switch (name) {
    case 'guard.go':
      return built('go', 'build', '-o', 'OUT', source);
    case 'guard.rs': {
      // With the serde_json that Cargo has at hand: a test fetches nothing.
      const project = join(folder, 'rust');
      mkdirSync(join(project, 'src'), { recursive: true });
      cpSync(source, join(project, 'src', 'main.rs'));
      const manifest = '[package]\nname = "guard"\nedition = "2024"\n[dependencies]\nserde_json = "1"\n[workspace]\n';
      writeFileSync(join(project, 'Cargo.toml'), manifest);
      const target = join(folder, 'target');
      const build = ['build', '--offline', '--manifest-path', join(project, 'Cargo.toml'), '--target-dir', target];
      return built('cargo', ...build) && [join(target, 'debug', `guard${exe}`)];
    }
    case 'guard.c':
      return built('cc', '-Wall', '-Wextra', '-Werror', '-o', 'OUT', source, '-lcjson');
    case 'guard.cpp':
      return built('c++', '-std=c++17', '-Wall', '-Wextra', '-Werror', '-o', 'OUT', source);
    case 'guard.mjs':
      return [process.execPath, source];
    case 'guard.ts':
      return [process.execPath, '--experimental-strip-types', '--no-warnings', source];
    case 'guard.py':
      return ['python3', 'python'].filter((python) => works(python, '--version')).map((python) => [python, source])[0];
    default:
      return undefined;
  }
}

test('every example gives the same answers', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'coy-hook-examples-'));
  t.after(() => rmSync(folder, { recursive: true, force: true, maxRetries: 5 }));
  const call = (path) =>
    JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: 'Write', tool_input: { file_path: path } });
  for (const name of readdirSync(EXAMPLES).filter((file) => file.startsWith('guard.'))) {
    const [command, ...args] = runnable(name, folder) ?? [];
    if (!command) {
      t.diagnostic(`${name} was not run here`);
      continue;
    }
    const run = (input) => spawnSync(command, args, { input, encoding: 'utf8' });
    for (const path of ['/work/.env', 'C:\\work\\.env', '.env']) {
      const { status, stderr } = run(call(path));
      assert.deepEqual(
        [status, stderr.trim()],
        [2, 'Secrets stand in .env. Ask the person to change it.'],
        `${name} ${path}`
      );
    }
    for (const input of [
      call('/work/a.env'),
      call('/work/.env.example'),
      JSON.stringify({ tool_input: { command: 'ls' } }),
    ]) {
      assert.equal(run(input).status, 0, `${name} ${input}`);
    }
    assert.equal(run('no JSON').status, 1, `${name}: what it cannot read is a failure and no verdict`);
  }
});
