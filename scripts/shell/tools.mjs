#!/usr/bin/env node
// Builds the shell that Coy brings along on Windows, from Linux: bash (unabashed), jq, awk (GoAWK), perl, the archives and iconv
// (native/coy-shell/unixtools), and the everyday tools (WinuxCmd).
//
//   node scripts/shell/tools.mjs --out <folder> [--perl-source <file.tar.gz>]
//
// It needs git, curl, unzip, make, a C compiler, Python, Go, rustup and MinGW-w64 with POSIX threads. Every source is held to a commit or a hash.
//
// The folder is the root that the shell sees as `/`: `usr/bin` with the programs, `usr/lib` with perl's modules, and `etc/fstab`, which
// makes `/tmp` the person's own temporary folder. Four programs have more than one name. An archive cannot
// hold links, so `shell.json` names them for whoever unpacks it, and has an id that changes with the contents.
//
// Five of them are changed (native/coy-shell/patches, native/coy-shell/perl), and a change that no longer fits stops the build. awk, jq and
// perl write CRLF on Windows unless a script asks them not to, and no script that was written for Bash does:
// `[ "$(jq -r .tool_name)" = Bash ]` would then compare "Bash\r". And bash gives each program the arguments that are right for it
// (docs/adr/0054): its own tools take theirs as they are typed, and so find /tmp and /c/x by themselves.
//
// Whoever passes on a changed perl passes on its source too. `--perl-source` puts together what goes with a release for that.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { availableParallelism, tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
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
  // The Artistic License, with what licenses/perl names
  perl: {
    url: 'https://www.cpan.org/src/5.0/perl-5.42.2.tar.xz',
    sha256: '0a585eeb9e363c0f80482ddb3571625250c2c86aeb408853e8ea50805cfb14bb',
  },
  // MIT, with bzip2, libmagic, tre (each under a BSD licence) and xz (0BSD)
  winuxcmd: { git: 'https://github.com/unixwin/WinuxCmd', commit: '010c86c42709017a40f3590eaaf60ac50628d3d7' },
  tools: {
    url: 'https://github.com/unixwin/WinuxCmd/releases/download/v1.2.11/WinuxCmd-1.2.11-win-x64.zip',
    sha256: 'e41b4362f8c83ba27932611f2bf6ecea8f4188732bcb0af08bae822c7e458af2',
  },
};

// The names winuxcmd.exe answers to. Left out: `awk`, which it lists and does not have, and `wpm`, which installs packages.
export const NAMES = `
[ arch b2sum base32 base64 basename basenc cal cat chattr chcon chgrp chmod chown chroot cksum clear cmp col column comm cp cpio csplit cut
cygpath d2u date dd df diff diff3 dir dircolors dirname dos2unix echo env envsubst expand expr factor false file find fmt fold free
getconf getfacl getopt groups head hexdump hmac256 hostid hostname id infocmp install join kill killall ldd less ln locale locate logger
logname look ls lsattr lsof man md5sum mkdir mkfifo mkgroup mknod mkpasswd mktemp more mpicalc mv namei nice nl nohup nproc numfmt od paste
patch pathchk pgrep pidof pinky pkill pldd pr printenv printf ps ptx pwd readlink realpath regtool renice reset rev rm rmdir runcon sdiff
seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split stdbuf strings stty sum sync tac tail tee test tic
timeout toe top touch tput tr tree true truncate tsort tty tzset u2d uname unexpand uniq unix2dos unlink updatedb uptime users vdir vmstat w
watch wc whereis which who whoami xargs xxd yes
`
  .trim()
  .split(/\s+/);

// Built here from the source of the same WinuxCmd. In a file with Windows line ends its own `grep 'x$'` finds nothing, in silence, and
// its own `du` and `stat` open every file to read it, so that a virus scanner goes through each of them first.
export const LINES = ['grep', 'egrep', 'fgrep', 'sed', 'du', 'stat'];
const RUST = '1.100.1'; // native/desktop/rust-toolchain.toml
const TARGET = 'x86_64-pc-windows-gnu';

// What native/coy-shell/unixtools answers to. WinuxCmd has none of them.
export const ARCHIVES = ['bunzip2', 'bzcat', 'bzip2', 'gunzip', 'gzip', 'iconv', 'unzip', 'zcat', 'zip'];

// What is built, and which other names each program answers to. The core copies these and knows no others (own_shell.rs).
export const PROGRAMS = ['awk', 'bash', 'jq', 'lines', 'perl', 'unixtools', 'winuxcmd'];
export const LINKS = { bash: ['sh'], lines: LINES, unixtools: ARCHIVES, winuxcmd: NAMES };

// A file of its own ends what holds without one: that /c is the drive C. So it says that too, as the one of Git for Windows does.
export const FSTAB = `none / cygdrive binary,posix=0,noacl,user 0 0
none /tmp usertemp binary,posix=0,noacl 0 0
`;

const OURS = fileURLToPath(new URL('../../native/coy-shell/', import.meta.url));
const PATCHES = join(OURS, 'patches');

function build(out, perlSource) {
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

    const go = (dir, program, env = {}) =>
      run(dir, 'go', ['build', '-trimpath', '-ldflags', '-s -w', '-o', join(bin, `${program}.exe`), '.'], {
        CGO_ENABLED: '0',
        GOARCH: 'amd64',
        GOOS: 'windows',
        ...env,
      });
    const awk = checkout('goawk');
    patch('goawk', awk);
    go(awk, 'awk', { GOFLAGS: '-mod=mod' });
    licence('goawk', join(awk, 'LICENSE.txt'));

    const unixtools = join(OURS, 'unixtools');
    // Without the commit, which Go would put in and with which every commit of Coy would be another program.
    go(unixtools, 'unixtools', { GOFLAGS: '-buildvcs=false' });
    // Go's own library and golang.org/x/text have the same licence.
    const text = execFileSync('go', ['list', '-m', '-f', '{{.Dir}}', 'golang.org/x/text'], { cwd: unixtools });
    licence('go', join(text.toString().trim(), 'LICENSE'));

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

    const winux = checkout('winuxcmd');
    patch('winuxcmd', winux);
    const target = join(work, 'target');
    run(work, 'rustup', ['toolchain', 'install', RUST, '--no-self-update', '--profile', 'minimal', '--target', TARGET]);
    run(
      join(winux, 'rust2'),
      'cargo',
      [`+${RUST}`, 'build', '--release', '--locked', '--offline', '--target', TARGET, '-p', 'lines'],
      {
        CARGO_TARGET_DIR: target,
        RUSTFLAGS: `--remap-path-prefix=${winux}=/winuxcmd -C link-arg=-Wl,--no-insert-timestamp -C strip=symbols`,
      }
    );
    copyFileSync(join(target, TARGET, 'release/lines.exe'), join(bin, 'lines.exe'));

    run(work, 'unzip', ['-q', fetched('tools')]);
    const tools = join(work, 'WinuxCmd-1.2.11-win-x64');
    copyFileSync(join(tools, 'usr/bin/winuxcmd.exe'), join(bin, 'winuxcmd.exe'));
    licence('winuxcmd', join(tools, 'LICENSE'));
    for (const file of readdirSync(join(tools, 'licenses'))) {
      licence(`winuxcmd-${basename(file, '.txt')}`, join(tools, 'licenses', file));
    }

    const archive = fetched('perl');
    run(work, join(OURS, 'perl/build.sh'), [archive, out]);
    if (perlSource) packPerlSource(archive, perlSource);
    // What MinGW puts into bash, jq and perl. Its packages bring the text along.
    licence('mingw-w64', '/usr/share/doc/mingw-w64-common/copyright');
    licence('mingw-w64-gcc', '/usr/share/doc/gcc-mingw-w64-x86-64-posix/copyright');

    writeFileSync(join(out, 'etc/fstab'), FSTAB);
    const made = readdirSync(bin).filter((file) => file.endsWith('.exe'));
    if (made.sort().join() !== PROGRAMS.map((name) => `${name}.exe`).join()) throw new Error(`built: ${made}`);
    // The core keeps a copy for as long as the id stays, so whatever changes in the folder has to change it.
    const hash = createHash('sha256').update(JSON.stringify(LINKS));
    for (const file of filesBelow(out)) hash.update(`\n${file}\n`).update(readFileSync(join(out, file)));
    writeFileSync(
      join(out, 'shell.json'),
      `${JSON.stringify({ id: hash.digest('hex').slice(0, 12), links: LINKS })}\n`
    );
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

// The archive as Perl publishes it, and the folder with Coy's changes and the build. The same contents make the same file.
function packPerlSource(archive, file) {
  const name = basename(file, '.tar.gz');
  const folder = mkdtempSync(join(tmpdir(), 'coy-perl-'));
  try {
    mkdirSync(dirname(file), { recursive: true });
    cpSync(join(OURS, 'perl'), join(folder, name), { recursive: true });
    copyFileSync(archive, join(folder, name, basename(SOURCES.perl.url)));
    const same = ['--sort=name', '--owner=0', '--group=0', '--numeric-owner', '--mtime=@0', '--mode=u+rwX,go+rX,go-w'];
    execFileSync('tar', [...same, '--use-compress-program=gzip -n', '-cf', file, name], { cwd: folder });
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

const filesBelow = (folder) =>
  readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(folder, join(entry.parentPath, entry.name)))
    .sort();

if (process.argv[1] && existsSync(process.argv[1]) && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: { out: { type: 'string' }, 'perl-source': { type: 'string' } } });
  if (!values.out) throw new Error('--out <folder> is missing');
  build(resolve(values.out), values['perl-source'] && resolve(values['perl-source']));
}
