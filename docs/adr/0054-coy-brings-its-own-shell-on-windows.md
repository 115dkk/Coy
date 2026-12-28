---
status: accepted (2026-12-28)
---

# Coy brings its own shell on Windows

Hooks are written for bash. Those of nearly every plugin for Claude Code are: they read the call with `jq`, compare with `[[ ]]`, pipe through `sed` and `awk`, and end with 2 to refuse. Windows has no bash. Claude Code takes the one that comes with Git for Windows. The owner's rule for Coy is that Git Bash is not accepted: it is there to run Git, it brings a layer that imitates Unix and has its own faults, and a computer without Git has no shell at all.

## Decisions

1. **The shell comes with Coy.** `core/native-tools/shell` holds four programs that need nothing else: [unabashed](https://github.com/skeeto/unabashed) as `bash`, [WinuxCmd](https://github.com/unixwin/WinuxCmd) for the everyday tools (one program with 171 names), [jq](https://github.com/jqlang/jq) and [GoAWK](https://github.com/benhoyt/goawk). Together they take 15 MB. All are under licences that let them go into a release (Unlicense and MIT).
2. **It is laid out once where the person's data is.** An archive cannot hold hard links, and an installation may lie where the person cannot write. The core copies the folder to `shell/<id>` in its data folder and makes the names there. The id changes with the contents, so an update that brings the same shell does nothing.
3. **Coy never looks for another bash.** Not for Git's, and never for `bash.exe` by its bare name, which on many computers is the launcher of WSL and does not find a Windows path. Which hooks go to bash and which to PowerShell stays as ADR 0039 has it.
4. **Lines end with LF.** awk and jq write CRLF on Windows by themselves. No script that was written for bash expects it, and `[ "$(jq -r .tool_name)" = Bash ]` would be false for ever. Both are changed in one place and built from their sources, held to a commit or a hash (`scripts/shell/tools.mjs`). Two builds give the same files.
5. **A suite chooses, not a feeling.** All candidates are young. Some 70 cases run on a real Windows beside Git Bash (`scripts/shell`), and each new version of a program has to pass them. A release starts the packed core and has it run a hook for bash.

## Considered

- **niubash** (MIT, with the same tools): one case fewer, a report about 32 GB of memory that is still open, and it brings gawk and Git under the GPL, which would have to be taken out.
- **BusyBox for Windows:** under the GPL, and its shell has no arrays. 28 of the 44 cases that need no Windows fail.
- **brush and gosh** (MIT, BSD): no signal traps or no process substitution yet.
- **Writing one:** years of work to arrive where these are.

## Consequences

As in Git Bash, an argument such as `/api/v1` for a Windows program becomes a path, unless `MSYS_NO_PATHCONV=1` is set, and `tool` does not find `tool.cmd`. A hook that relies on a program which only Git Bash has, `perl` for one, does not find it here.

unabashed is two months old, and most of its commits were written with an AI. The suite is what we go by. Should it fail us, only the program behind `bash.exe` has to be another one.

Whether Microsoft Defender objects to unsigned programs like these is not known: its live protection is off on the computers that build Coy.
