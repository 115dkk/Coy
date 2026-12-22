import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

function fixture(t, files) {
  const cwd = mkdtempSync(join(tmpdir(), 'brand-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  execFileSync('git', ['init', '-q'], { cwd });
  for (const [file, text] of Object.entries(files)) {
    mkdirSync(dirname(join(cwd, file)), { recursive: true });
    writeFileSync(join(cwd, file), text);
  }
  execFileSync('git', ['add', '-f', '.'], { cwd });
  writeFileSync(join(cwd, 'untracked'), 'MIXDOG_NEW_FLAG');
  return {
    run: (mode) => spawnSync(process.execPath, [fileURLToPath(new URL('apply.mjs', import.meta.url)), mode], { cwd, encoding: 'utf8' }),
    read: (file) => readFileSync(join(cwd, file), 'utf8'),
  };
}

test('check reports each problem without writing, including unknown and constructed names', (t) => {
  const text = 'MIXDOG_GRAPH_BIN MIXDOG_NEW_FLAG\n`MIXDOG_${x}`\n.mixdog/ mixdogd';
  const { run, read } = fixture(t, { a: text });
  const result = run('--check');
  assert.equal(result.status, 1);
  assert.equal(result.stderr, 'a:1: MIXDOG_GRAPH_BIN\na:1: MIXDOG_NEW_FLAG\na:2: MIXDOG_\na:3: .mixdog\na:3: mixdogd\n');
  assert.equal(read('a'), text);
  assert.equal(run('--write').status, 0);
  assert.match(read('a'), /COY_GRAPH_BIN MIXDOG_NEW_FLAG\n`MIXDOG_/);
});

test('tracked whole names only, with exemptions, binary safety and idempotent writes', (t) => {
  const unchanged = 'MIXDOG_TEST_LIVE_OFFICE MIXDOG_MCP_SERVER_NAME _MIXDOG_HOME mixdogd-npm\r\n' +
    '// brand-keep-next-line: upstream\r\n.mixdog\r\nMIXDOG_XYZ // brand-keep: example\r\n';
  const file = '.github/workflows/a.yml';
  const { run, read } = fixture(t, {
    [file]: `${unchanged}mixdogd .mixdog/ MIXDOG_ASKPASS_TOKEN`,
    'a/corpus/.sample': 'mixdogd', 'docs/deep/page': 'mixdogd', 'file.lock': 'mixdogd', binary: 'mixdogd\0',
  });
  for (let i = 0; i < 2; i++) {
    assert.equal(run('--write').status, 0);
    assert.equal(read(file), `${unchanged}coyd .coy/ COY_ASKPASS_TOKEN`);
    assert.equal(read('binary'), 'mixdogd\0');
    assert.equal(read('docs/deep/page'), 'mixdogd');
    assert.equal(run('--check').status, 0);
  }
});

test('a name right after an escaped newline, as in JSON strings, is still a name', (t) => {
  const text = '{"log": "started\\nMIXDOG_GRAPH_BIN=1\\n.mixdog/x\\tmixdogd"}\n';
  const { run, read } = fixture(t, { 'fixture.json': text });
  const result = run('--check');
  assert.equal(result.status, 1);
  assert.equal(result.stderr, 'fixture.json:1: MIXDOG_GRAPH_BIN\nfixture.json:1: .mixdog\nfixture.json:1: mixdogd\n');
  assert.equal(run('--write').status, 0);
  assert.equal(read('fixture.json'), '{"log": "started\\nCOY_GRAPH_BIN=1\\n.coy/x\\tcoyd"}\n');
  assert.equal(run('--check').status, 0);
});

test('the name people read is Coy, and a comment may speak of Mixdog', (t) => {
  const comments = '// Mixdog did this too\n  /* Mixdog */\n   * Mixdog\n';
  const { run, read } = fixture(t, {
    'src/a.rs': `${comments}say("Mixdog을 다시 시작하세요. Mixdog로 돌아가세요."); // as Mixdog\n*name = "\\nMixdog's";\n`,
    'src/rules/a.md': '# Mixdog setup\nMixdog keeps it.\n',
    'run.sh': '# Mixdog\necho Mixdog\n',
    'src/names.rs': '"MixdogTable" "MixdogPivot1" PluginFormat::Mixdog MixdogTables "Mixdog-Window" "X-Mixdog-Gmail-Account" "Copyright (C) Mixdog"\n',
    'src/client.rs': 'browser == "Mixdog App"; say("Restart Mixdog Desktop to pick it up."); "{\\"name\\":\\"Mixdog Desktop\\"}"\n',
    'README.md': 'Coy comes from Mixdog.\n', 'native/core/crates/mixdog-import/src/a.rs': '"Quit Mixdog"\n',
  });
  assert.equal(run('--check').status, 1);
  assert.equal(run('--write').status, 0);
  assert.equal(read('src/a.rs'), `${comments}say("Coy를 다시 시작하세요. Coy로 돌아가세요."); // as Coy\n*name = "\\nCoy's";\n`);
  assert.equal(read('src/rules/a.md'), '# Coy setup\nCoy keeps it.\n');
  assert.equal(read('run.sh'), '# Mixdog\necho Coy\n');
  assert.equal(
    read('src/names.rs'),
    '"CoyTable" "CoyPivot1" PluginFormat::Mixdog MixdogTables "Mixdog-Window" "X-Mixdog-Gmail-Account" "Copyright (C) Mixdog"\n'
  );
  // What a client calls itself is no text for people.
  assert.equal(read('src/client.rs'), 'browser == "Mixdog App"; say("Restart Coy Desktop to pick it up."); "{\\"name\\":\\"Mixdog Desktop\\"}"\n');
  assert.equal(read('README.md'), 'Coy comes from Mixdog.\n');
  assert.equal(read('native/core/crates/mixdog-import/src/a.rs'), '"Quit Mixdog"\n');
  assert.equal(run('--check').status, 0);
});
