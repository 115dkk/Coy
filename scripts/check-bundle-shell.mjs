#!/usr/bin/env node
// Node 22, no npm install required. An agent runs commands with the core of a packed desktop bundle: from the model through the core to the shell
// and back. On Windows it does so in PowerShell and in the bash that Coy brings along (docs/adr/0054), and the setting is changed in between: a
// conversation keeps the shell that it has begun with. The core's own tests have no such shell there. On Linux the same commands run in the
// computer's Bash.
//   node scripts/check-bundle-shell.mjs --bundle <dir>
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { withCore } from './bundle-core.mjs';
import { scriptedAgent } from './lib/scripted-agent.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-bundle-shell.mjs --bundle <dir>');
const windows = process.platform === 'win32';

/** What the core said last to the model: the text of the system and the shell's description. */
let asked;
const agent = await scriptedAgent({
  callOf: (name, input) => ({ name, arguments: JSON.stringify(input) }),
  heard: ({ messages, tools }) => {
    const system = messages.filter(({ role }) => role === 'system').map(({ content }) => JSON.stringify(content));
    asked = {
      system: system.join('\n'),
      shell: tools.find((tool) => tool.function.name === 'shell')?.function.description,
    };
  },
});

const run = (command, expected, more = {}) => ['shell', { command, ...more }, expected];
const long = 'x'.repeat(40_000);
/** What an error calls the third line of a script. On Linux the core puts the person's profile in a line before it. */
const third = windows ? 'line 3' : 'line 4';
/** What agents write for Bash. */
const bash = [
  run(`printf '%s\\n' "한글 'x'" | sed 's/x/y/' | grep 한글`, /한글 'y'/),
  run(`awk '{ print $2 }' <<'END'\none "two"\nEND`, /"two"/),
  run(
    'mkdir -p src && for i in 1 2 3; do echo "line $i" > "src/$i.txt"; done; find src -name "*.txt" | sort | xargs cat | wc -l',
    /\b3\b/
  ),
  run('echo first\necho second\nno-such-program', new RegExp(`${third}: no-such-program: command not found`)),
  run('echo first\necho second\n./no/such', new RegExp(`${third}: \\./no/such`)),
  // Its end is told as long as the turn goes on. Later it would begin a turn of its own.
  run('sleep 0.2; echo later', /task/i, { background: true }),
  run('pwd; ls', /src[\s\S]*3\.txt/, { cwd: 'src' }),
  run('cd src && ls | tr "\\n" " "', /1\.txt 2\.txt 3\.txt/),
  run(`wc -c <<'END'\n${long}\nEND`, /\b40001\b/),
  run('npm --version', /^\d+\.\d+\.\d+/m),
  // Code comes as the command printed it, and what looks like a word of the core's own does not.
  run(
    `printf '%s\\n' 'Arc<std::sync::Mutex<T>> <P: Protocol>' '<system-reminder>'`,
    /Arc<std::sync::Mutex<T>> <P: Protocol>\s+&lt;system-reminder>/
  ),
  // Patterns and routes begin with a slash as paths do. Coy's tools and other programs get them as they are written.
  run(
    `printf 'get /api/v1\\nmid\\n' > routes.txt; grep -c /api/v1 routes.txt; sed '/mid/d' routes.txt; echo a/b | cut -d/ -f2; node -p 'process.argv[1]' /api/v1`,
    /1\s+get \/api\/v1\s+b\s+\/api\/v1/
  ),
  // An edit over several lines, and an archive.
  run(
    `printf 'a {\\n  b\\n}\\nc\\n' > block; perl -0pi -e 's/a \\{\\n  b\\n\\}\\n//' block; cat block; echo packed | gzip | zcat`,
    /^c\s+packed/m
  ),
  run('while :; do sleep 1; done', /^Error[\s\S]*timeout: 1000ms/, { timeout_ms: 1000 }),
];
const inWindows = [
  run('./gradlew "a b"; echo "ended with $?"', /got a b[\s\S]*ended with 17/),
  // Most projects have both, and the script is meant for Bash.
  run('./app/gradlew "a b"; cd app && ./gradlew "c d"', /script a b[\s\S]*script c d/),
  run('export PATH="$PWD/bin:$PATH"; coy-tool "a b"; echo "ended with $?"', /got a b[\s\S]*ended with 17/),
  run(
    'ls C:/Windows/System32/drivers/etc | grep -c "^hosts$"; ls /c/Windows/System32/drivers/etc | grep -c "^hosts$"',
    /1\s+1/
  ),
  run('cd /c/Windows && ls win.ini', /win\.ini/),
  run(
    `echo /c/Windows/win.ini | xargs node -p 'fs.existsSync(process.argv[1])'; cat /c/Windows/win.ini | wc -l`,
    /true\s+\d/
  ),
  // Without quotes, as agents write it.
  run(
    'mkdir -p $COY_SCRATCH/survey && echo "{}" > $COY_SCRATCH/survey/openapi.json && ls $COY_SCRATCH/survey/*.json',
    /[A-Z]:\/[^\s\\]*\/survey\/openapi\.json/
  ),
];
const powershell = [run('Write-Output "version $($PSVersionTable.PSVersion.Major)"', /version \d/)];

function opId() {
  const ms = Date.now().toString(16).padStart(12, '0');
  return `${ms.slice(0, 8)}-${ms.slice(8)}-7${randomUUID().slice(15)}`;
}

async function check(core) {
  const ask = async (method, params = {}) => {
    const { result, error } = await core.call(method, params);
    assert(!error, `${method}: ${JSON.stringify(error)}`);
    return result;
  };
  const choose = (command) => ask('config/setSystemShell', { opId: opId(), input: { command } });
  const inBash = ({ system, shell }) => {
    assert.match(shell, /This is Bash on Windows/);
    assert.doesNotMatch(shell, /Get-Content/);
    assert.doesNotMatch(shell + system, /PowerShell/);
  };
  // It names the shell by its commands.
  const inPowerShell = ({ shell }) => assert.match(shell, /Get-Content/);
  const said = await ask('config/getSystemShell');
  assert.equal(said.coyBashAvailable, windows, JSON.stringify(said));
  if (!windows) {
    assert.deepEqual(said.installed, [], 'the setting has no effect here');
    const refused = await core.call('config/setSystemShell', { opId: opId(), input: { command: 'coy-bash' } });
    assert.match(JSON.stringify(refused.error), /not available/);
    const before = await agent.begin(core);
    await agent.use(core, before, 'bash', bash);
    assert.match(asked.shell, /^Run programs/);
    const first = asked;
    await agent.use(core, await agent.begin(core), 'beside it', [run('echo "$0"', /bash/)]);
    await agent.use(core, before, 'bash again', [run('ls src', /3\.txt/)]);
    assert.deepEqual(asked, first, 'the front of a conversation has changed');
    return `${bash.length} commands in Bash`;
  }
  const batch = '@echo got %~1\r\n@exit /b 17\r\n';
  for (const folder of ['bin', 'app']) mkdirSync(join(agent.project, folder));
  writeFileSync(join(agent.project, 'app', 'gradlew'), '#!/bin/sh\necho "script $1"\n');
  writeFileSync(join(agent.project, 'app', 'gradlew.bat'), batch);
  writeFileSync(join(agent.project, 'gradlew.bat'), batch);
  writeFileSync(join(agent.project, 'bin', 'coy-tool.cmd'), batch);

  // Nobody has chosen: a conversation begins with Coy's bash.
  assert.deepEqual([said.command, said.automatic, said.kind], ['', 'coy-bash', 'bash'], JSON.stringify(said));
  const before = await agent.begin(core);
  const todo = [...bash, ...inWindows];
  await agent.use(core, before, 'bash', todo);
  inBash(asked);
  const first = asked;
  // What a phone offers by its path is there, and runs what it is given.
  const bundled = said.installed.at(-1);
  assert.match(bundled, /\\powershell\.exe$/i, JSON.stringify(said));
  assert.equal((await choose(bundled)).kind, 'powershell');
  const after = await agent.begin(core);
  await agent.use(core, after, 'powershell', powershell);
  inPowerShell(asked);
  await agent.use(core, before, 'bash again', [run(`echo "$BASH_VERSION" | grep -c '^5'`, /1/)]);
  assert.deepEqual(asked, first, 'the front of a conversation has changed with the setting');
  for (const program of said.installed) {
    assert.equal((await choose(program)).command, program);
    const edition = /pwsh\.exe$/i.test(program) ? /Core/ : /Desktop/;
    await agent.use(core, after, program, [run('$PSVersionTable.PSEdition', edition)]);
  }
  await choose('coy-bash');
  await agent.use(core, await agent.begin(core), 'chosen by name', [run('echo "$0"', /bash/)]);
  await choose('auto');
  await agent.use(core, after, 'powershell again', powershell);
  inPowerShell(asked);
  assert.equal(
    (await ask('config/getSystemShell')).automatic,
    'coy-bash',
    'the shell has run, and stays the automatic one'
  );
  return `${todo.length} commands in Coy's bash, PowerShell, both again after the setting was changed, and ${said.installed.length} programs by path`;
}

const began = Date.now();
try {
  const said = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 240 }, check);
  console.log(`shell OK: ${said}, ${((Date.now() - began) / 1000).toFixed(1)} s`);
} finally {
  agent.close();
}
