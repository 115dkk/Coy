#!/usr/bin/env node
// Builds the shell that Coy brings along on Windows, from Linux: bash (unabashed), jq, awk (GoAWK) and the everyday tools (WinuxCmd).
//
//   node scripts/shell/tools.mjs --out <folder>
//
// It needs git, curl, unzip, make, Go and MinGW-w64 with POSIX threads. Every source is held to a commit or a hash.
//
// The folder is the root that the shell sees as `/`: `usr/bin` with the programs, and `etc/fstab`, which makes `/tmp` the person's own
// temporary folder. One program answers to 176 names, and the shell to two. An archive cannot hold links, so `shell.json` names them for
// whoever unpacks it, and has an id that changes with the contents.
//
// Three of them are changed (native/coy-shell/patches), and a change that no longer fits stops the build. awk and jq write CRLF on Windows
// unless a script asks them not to, and no script that was written for Bash does: `[ "$(jq -r .tool_name)" = Bash ]` would then compare
// "Bash\r". And bash gives each program the arguments that are right for it (docs/adr/0054): awk and jq take theirs as they are typed, and
// so find /tmp and /c/x by themselves.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { availableParallelism, tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

export const SOURCES = {
  // v0.10.1, Unlicense
  unabashed: { git: 'https://github.com/skeeto/unabashed', commit: 'b8f9c563fe8e4f3ed7e7f4f6af7b38e64797e743' },
  // v1.34.0, MIT
  goawk: { git: 'https://github.com/benhoyt/goawk', commit: 'efb26c60c592ed6c645fd5121b674200d4101a34' },
  // MIT, with Oniguruma (BSD-2-Clause) and decNumber (ICU)
  jq: {
    url: 'https://github.com/jqlang/jq/releases/download/jq-1.8.2/jq-1.8.2.tar.gz',
    sha256: '71b8d6e8f5fe81f6c6d0d110e3892251f6ce76ed095abd315e26e6e1193af3af',
  },
  // MIT, with bzip2, libmagic, tre (each under a BSD licence) and xz (0BSD)
  winuxcmd: {
    url: 'https://github.com/unixwin/WinuxCmd/releases/download/v1.2.11/WinuxCmd-1.2.11-win-x64.zip',
    sha256: 'e41b4362f8c83ba27932611f2bf6ecea8f4188732bcb0af08bae822c7e458af2',
  },
};

// The names winuxcmd.exe answers to. Left out: `awk`, which it lists and does not have, and `wpm`, which installs packages.
export const NAMES = `
[ arch b2sum base32 base64 basename basenc cal cat chattr chcon chgrp chmod chown chroot cksum clear cmp col column comm cp cpio csplit cut
cygpath d2u date dd df diff diff3 dir dircolors dirname dos2unix du echo egrep env envsubst expand expr factor false fgrep file find fmt fold free
getconf getfacl getopt grep groups head hexdump hmac256 hostid hostname id infocmp install join kill killall ldd less ln locale locate logger
logname look ls lsattr lsof man md5sum mkdir mkfifo mkgroup mknod mkpasswd mktemp more mpicalc mv namei nice nl nohup nproc numfmt od paste
patch pathchk pgrep pidof pinky pkill pldd pr printenv printf ps ptx pwd readlink realpath regtool renice reset rev rm rmdir runcon sdiff
sed seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split stat stdbuf strings stty sum sync tac tail tee test tic
timeout toe top touch tput tr tree true truncate tsort tty tzset u2d uname unexpand uniq unix2dos unlink updatedb uptime users vdir vmstat w
watch wc whereis which who whoami xargs xxd yes
`
  .trim()
  .split(/\s+/);

// A file of its own ends what holds without one: that /c is the drive C. So it says that too, as the one of Git for Windows does.
export const FSTAB = `none / cygdrive binary,posix=0,noacl,user 0 0
none /tmp usertemp binary,posix=0,noacl 0 0
`;

const PATCHES = fileURLToPath(new URL('../../native/coy-shell/patches/', import.meta.url));

function build(out) {
  const work = mkdtempSync(join(tmpdir(), 'coy-shell-'));
  const run = (cwd, command, args, env = {}) =>
    execFileSync(command, args, { cwd, env: { ...process.env, ...env }, stdio: ['ignore', 'ignore', 'inherit'] });
  const checkout = (name) => {
    const dir = join(work, name);
    mkdirSync(dir);
    run(dir, 'git', ['init', '-q']);
    run(dir, 'git', ['fetch', '-q', '--depth', '1', SOURCES[name].git, SOURCES[name].commit]);
    run(dir, 'git', ['-c', 'advice.detachedHead=false', 'checkout', '-q', 'FETCH_HEAD']);
    return dir;
  };
  const fetched = (name) => {
    const file = join(work, `${name}.archive`);
    run(work, 'curl', ['-sSfL', '--retry', '3', '-o', file, SOURCES[name].url]);
    const hash = createHash('sha256').update(readFileSync(file)).digest('hex');
    if (hash !== SOURCES[name].sha256) throw new Error(`${SOURCES[name].url} has the hash ${hash}`);
    return file;
  };
  // Outside of a repository git takes the paths in a patch as they are, and one line that does not fit fails the whole.
  const patch = (name, dir) =>
    run(dir, 'git', ['apply', join(PATCHES, `${name}.patch`)], { GIT_CEILING_DIRECTORIES: work });
  const licence = (name, file) => copyFileSync(file, join(out, 'licenses', `${name}.txt`));

  try {
    for (const folder of ['etc', 'licenses', 'usr/bin']) mkdirSync(join(out, folder), { recursive: true });
    const bin = join(out, 'usr/bin');
    const cc = 'x86_64-w64-mingw32-gcc-posix';

    const shell = checkout('unabashed');
    patch('unabashed', shell);
    // A fork tells its own build from another by the time it was built. Here that is the commit, so that two builds are alike.
    const built = { SOURCE_DATE_EPOCH: String(Number.parseInt(SOURCES.unabashed.commit.slice(0, 8), 16)) };
    const flags = [
      '-std=c++20',
      '-DCOYARGS=1',
      '-nostartfiles',
      '-fno-exceptions',
      '-O2',
      '-s',
      '-Wl,--no-insert-timestamp',
    ];
    run(shell, cc.replace('gcc', 'g++'), [...flags, '-o', join(bin, 'bash.exe'), 'main_win32.cpp'], built);
    licence('unabashed', join(shell, 'UNLICENSE'));

    const awk = checkout('goawk');
    patch('goawk', awk);
    run(awk, 'go', ['build', '-trimpath', '-ldflags', '-s -w', '-o', join(bin, 'awk.exe'), '.'], {
      CGO_ENABLED: '0',
      GOARCH: 'amd64',
      GOFLAGS: '-mod=mod',
      GOOS: 'windows',
    });
    licence('goawk', join(awk, 'LICENSE.txt'));

    run(work, 'tar', ['xzf', fetched('jq'), '--no-same-owner']);
    const jq = join(work, 'jq-1.8.2');
    patch('jq', jq);
    run(jq, './configure', [
      ...['--host=x86_64-w64-mingw32', '--with-oniguruma=builtin', '--disable-maintainer-mode'],
      ...['--disable-shared', '--enable-static', '--enable-all-static'],
      ...[`CC=${cc}`, 'CFLAGS=-O2 -s', 'LDFLAGS=-Wl,--no-insert-timestamp'],
    ]);
    run(jq, 'make', [`-j${availableParallelism()}`]);
    copyFileSync(join(jq, 'jq.exe'), join(bin, 'jq.exe'));
    licence('jq', join(jq, 'COPYING'));

    run(work, 'unzip', ['-q', fetched('winuxcmd')]);
    const tools = join(work, 'WinuxCmd-1.2.11-win-x64');
    copyFileSync(join(tools, 'usr/bin/winuxcmd.exe'), join(bin, 'winuxcmd.exe'));
    licence('winuxcmd', join(tools, 'LICENSE'));
    for (const file of readdirSync(join(tools, 'licenses'))) {
      licence(`winuxcmd-${basename(file, '.txt')}`, join(tools, 'licenses', file));
    }

    writeFileSync(join(out, 'etc/fstab'), FSTAB);
    const links = { bash: ['sh'], winuxcmd: NAMES };
    const hash = createHash('sha256').update(FSTAB).update(JSON.stringify(links));
    for (const name of ['awk', 'bash', 'jq', 'winuxcmd']) hash.update(readFileSync(join(bin, `${name}.exe`)));
    writeFileSync(join(out, 'shell.json'), `${JSON.stringify({ id: hash.digest('hex').slice(0, 12), links })}\n`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: { out: { type: 'string' } } });
  if (!values.out) throw new Error('--out <folder> is missing');
  build(resolve(values.out));
}
