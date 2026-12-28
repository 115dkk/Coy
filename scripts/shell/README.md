# Can this shell run Coy's hooks and commands?

Run from the repository root with Node 22. Nothing is installed. On Linux, use Bash 5.2, GNU tools, Git and jq 1.7 or newer, whose answers are recorded:

```sh
node scripts/shell/suite.mjs --shell bash=/bin/bash
node --test scripts/shell/suite.test.mjs
```

On Windows the workflow [`shell`](../../.github/workflows/shell.yml) does it: it fetches the candidates and their tools by their hashes, runs the suite beside Git Bash and keeps the table and all results as an artifact. A shell is given as `--shell name=<bash.exe>,<folder>,…`, with its `sh.exe` beside it.

The shell's folder comes first on `PATH`, then the listed folders, then Node and Windows. Git Bash is a comparison, not the source of the answers. The UNC check uses the runner's own `\\localhost\C$` share.

Each case runs twice in fresh directories, with 25 seconds per attempt. We compare stdout, stderr and status, normalizing CRLF and temporary paths. A disagreement between runs is flaky. Failures and flakes exit 1 unless the shell has a `?` prefix or `known.json` gives a reason, for example `{"niubash":{"windows/crlf":"Does not read CRLF scripts yet"}}`.

Timings (median of 40 starts, 200 external calls, 50 five-stage pipelines) and Windows probes are observations, not gates. Compare killing just the shell with closing its job, then check Ctrl+Break traps and status (73 for INT or TERM). CP949 bytes for `한글` are `C7-D1-B1-DB`.

## Add a case

- Give `cases/*.sh` one subject and a first-line comment. Run `node scripts/shell/suite.mjs --record` on Linux and review `cases/expected.json`. Only edit `linuxOnly` by hand, giving the reason. Recording preserves it.
- For Windows only, follow `windows/korean.sh`: source `../lib.sh`, call `check "name" "$got" "wanted"`, finish with `ok`. Only `windows/hook.sh` gets JSON on stdin and finishes with `ok 2`.
