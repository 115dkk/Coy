// Coy as it lies on a Windows where somebody has installed it (docs/adr/0028, docs/adr/0051), for the lab: a home with a folder for each version.
// An update gives the core another folder. Windows keeps the rules of its firewall by the path of a program, so what listens for the phone must
// not change its own.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { appendFileSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { until } from './until.mjs';

const [OLDER, NEWER] = ['0.0.1', '0.0.2'];
const PORT = 'coy-port.exe';

/** What PowerShell answers, as a list. The values that it needs come from the environment, so that no path is read as a command. */
function ask(command, values = {}) {
  const env = { ...process.env, ...values };
  const said = execFileSync(
    'pwsh',
    ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', `$ErrorActionPreference = 'Stop'; ${command}`],
    {
      env,
      encoding: 'utf8',
      timeout: 120_000,
    }
  );
  return said.trim() ? [JSON.parse(said)].flat() : [];
}

const lower = (paths) => paths.map((path) => path.toLowerCase());

export class Installed {
  constructor(home) {
    this.home = home;
    this.program = join(home, PORT);
    this.version = OLDER;
  }

  /** Lays the unpacked bundle out as version 0.0.1 of a home beside it. It is moved, since it is large. */
  static of(bundle) {
    const home = join(dirname(bundle), 'Coy');
    mkdirSync(join(home, 'versions'), { recursive: true });
    writeFileSync(join(home, 'state.json'), JSON.stringify({ current: OLDER }));
    renameSync(bundle, join(home, 'versions', OLDER));
    // As on a person's computer: what no rule allows does not come in. Without a firewall everything would count as allowed. No question
    // is wanted here, since it would lie over the desktop that the lab looks at.
    ask('Set-NetFirewallProfile -All -Enabled True -DefaultInboundAction Block -NotifyOnListen False');
    return new Installed(home);
  }

  get core() {
    return join(this.home, 'versions', this.version, 'core');
  }

  /** The programs that listen at the port. */
  at(port) {
    const listening =
      'Get-NetTCPConnection -State Listen -LocalPort $env:LAB_PORT | ForEach-Object { (Get-Process -Id $_.OwningProcess).Path }';
    return ask(`ConvertTo-Json @(${listening} | Sort-Object -Unique)`, { LAB_PORT: String(port) });
  }

  /** The rules of the firewall for every program in the home. */
  rules() {
    const found = `Get-NetFirewallApplicationFilter | Where-Object { $_.Program -and $_.Program.StartsWith($env:LAB_HOME, 'OrdinalIgnoreCase') } | ForEach-Object {
      $rule = $_ | Get-NetFirewallRule
      [pscustomobject]@{ name = $rule.Name; action = "$($rule.Action)"; program = $_.Program }
    }`;
    return ask(`ConvertTo-Json @(${found})`, { LAB_HOME: this.home });
  }

  /** The person says yes to Windows, for the program that listens. Until then the core has to hear that nobody may come in. */
  async allow(core) {
    await this.hears(core, 'blocked');
    for (const { name } of this.rules()) ask('Remove-NetFirewallRule -Name $env:LAB_RULE', { LAB_RULE: name });
    ask(
      'New-NetFirewallRule -DisplayName Coy -Direction Inbound -Action Allow -Protocol TCP -Program $env:LAB_PROGRAM | Out-Null',
      {
        LAB_PROGRAM: this.program,
      }
    );
  }

  /** The next version comes, with a program for the port that is another file. The core has to be stopped. What it had started may end a
   *  moment after it, and Windows moves no folder that a program runs from. */
  async update() {
    const before = this.core;
    this.version = NEWER;
    await until('the folder of the version before', () => {
      try {
        renameSync(dirname(before), dirname(this.core));
        return true;
      } catch (error) {
        if (!['EPERM', 'EACCES', 'EBUSY'].includes(error.code)) throw error;
        return false;
      }
    });
    appendFileSync(join(this.core, PORT), 'another build');
    writeFileSync(join(this.home, 'state.json'), JSON.stringify({ current: NEWER, previous: OLDER }));
  }

  /** One program listens, it is the one in the home, and it is the one that this version has brought. */
  async listens(core, port) {
    assert.deepEqual(lower(this.at(port)), lower([this.program]), 'who listens at the port for phones');
    assert.ok(
      readFileSync(this.program).equals(readFileSync(join(this.core, PORT))),
      `${basename(this.program)} is the one of ${this.version}`
    );
    await this.hears(core, 'allowed');
  }

  /** What the core has heard from the firewall about the program that listens. */
  hears(core, word) {
    return until(`the word of the firewall that phones are ${word}`, async () => {
      const { listener } = await core.call('reach/read', {});
      return listener.firewall === word;
    });
  }
}
