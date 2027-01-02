# Can this shell run Coy's hooks and commands?

Run from the repository root with Node 22. Nothing is installed. On Linux, use Bash 5.2, GNU tools, Git and jq 1.7 or newer, whose answers are recorded:

```sh
node scripts/shell/suite.mjs --shell bash=/bin/bash
node --test scripts/shell/suite.test.mjs scripts/shell/tools.test.mjs
```

On Windows the workflow [`shell`](../../.github/workflows/shell.yml) does it. It builds the shell that Coy brings along with `tools.mjs`, as a release does, runs the suite with it beside Git Bash and keeps the table and all results as an artifact. A shell is given as `--shell name=<bash.exe>,<folder>,…`, with its `sh.exe` beside it.

The shell's folder comes first on `PATH`, then the listed folders, then Node and Windows. Git Bash is a comparison, not the source of the answers. The UNC check uses the runner's own `\\localhost\C$` share.

Each case runs twice in fresh directories, with 25 seconds per attempt. We compare stdout, stderr and status, normalizing CRLF and temporary paths. A disagreement between runs is flaky. Failures and flakes exit 1 unless the shell has a `?` prefix or `known.json` gives a reason, for example `{"niubash":{"windows/crlf":"Does not read CRLF scripts yet"}}`.

Timings (median of 40 starts, 200 external calls, 50 five-stage pipelines) and Windows probes are observations, not gates. Compare killing just the shell with closing its job, then check Ctrl+Break traps and status (73 for INT or TERM). CP949 bytes for `한글` are `C7-D1-B1-DB`.

Here a script runs by itself. Coy also puts a search for `tool.cmd` in front of an agent's command, so `windows/cmd_lookup.sh` fails here and an agent's `npm` works. `scripts/check-bundle-shell.mjs` tries that with a packed core.

## What Coy brings along

`node scripts/shell/tools.mjs --out <folder>` builds it on Linux: [unabashed](https://github.com/skeeto/unabashed) as `bash`, [GoAWK](https://github.com/benhoyt/goawk), [jq](https://github.com/jqlang/jq), [Perl](https://www.perl.org), Coy's own [`unixtools`](../../native/coy-shell/unixtools) for archives and iconv, and [WinuxCmd](https://github.com/unixwin/WinuxCmd) for the everyday tools. It takes about five minutes, most of them for perl. The changes are in [`native/coy-shell/patches`](../../native/coy-shell/patches) and [`native/coy-shell/perl`](../../native/coy-shell/perl): awk, jq and perl end their lines with LF as scripts for Bash expect, and each program gets the arguments that are right for it ([ADR 0054](../../docs/adr/0054-coy-brings-its-own-shell-on-windows.md)). The folder is the root that the shell sees: its `etc/fstab` makes `/tmp` the person's temporary folder, and `shell.json` names the hard links that whoever unpacks it has to make.

`grep`, `egrep`, `fgrep`, `sed`, `du` and `stat` are one program of its own, `lines.exe`, which the script builds from WinuxCmd's Rust source with a toolchain that it gets through rustup. Their tests are in the changed source: `cargo +1.100.1 test --locked --offline -p lines -- grep:: sed:: du:: stat::` in `rust2`. `du` and `stat` are there because WinuxCmd's own open every file for reading, which has a virus scanner go through each of them.

`grep` and `sed` take LF and CRLF alike as the end of a line. What they print has LF, and `sed -i` leaves each line the end that it had. Whoever names a CR in the pattern or the script gets the bytes as they are, and so does `-z`, `grep -U` and `sed -b`. `grep -b` counts the bytes of the file. `grep -P` goes to WinuxCmd's own program, which has PCRE2 and reads the bytes as they are. The cases for Windows look at the bytes themselves, because the suite takes the CR out of what it compares.

## Add a case

- Give `cases/*.sh` one subject and a first-line comment. Run `node scripts/shell/suite.mjs --record` on Linux and review `cases/expected.json`. Only edit `linuxOnly` by hand, giving the reason. Recording preserves it.
- For Windows only, follow `windows/korean.sh`: source `../lib.sh`, call `check "name" "$got" "wanted"`, finish with `ok`. Only `windows/hook.sh` gets JSON on stdin and finishes with `ok 2`.
