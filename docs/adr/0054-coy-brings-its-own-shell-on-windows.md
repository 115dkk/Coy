---
status: accepted (2026-12-28), amended 2026-12-29 (agents' commands), 2026-12-31 (arguments, perl and archives), 2027-01-01 (the default, line ends, lists of paths), 2027-01-02 (cut characters, `du`, refusals)
---

# Coy brings its own shell on Windows

Hooks are written for bash. Those of nearly every plugin for Claude Code are: they read the call with `jq`, compare with `[[ ]]`, pipe through `sed` and `awk`, and end with 2 to refuse. Windows has no bash. Claude Code takes the one that comes with Git for Windows. The owner's rule for Coy is that Git Bash is not accepted: it is there to run Git, it brings a layer that imitates Unix and has its own faults, and a computer without Git has no shell at all.

## Decisions

1. **The shell comes with Coy.** `core/native-tools/shell` holds programs that need nothing else: [unabashed](https://github.com/skeeto/unabashed) as `bash`, [WinuxCmd](https://github.com/unixwin/WinuxCmd) for the everyday tools (one program with 176 names), [jq](https://github.com/jqlang/jq) and [GoAWK](https://github.com/benhoyt/goawk). Together they take 15 MB, and since 2026-12-31 perl and the archives 21 MB more. All are under licences that let them go into a release.
2. **It is laid out once where the person's data is.** An archive cannot hold hard links, and an installation may lie where the person cannot write. The core copies the folder to `shell/<id>` in its data folder and makes the names there. The id changes with the contents, every module of perl among them, so an update that brings the same shell does nothing.
3. **Coy never looks for another bash.** Not for Git's, and never for `bash.exe` by its bare name, which on many computers is the launcher of WSL and does not find a Windows path. Which hooks go to bash and which to PowerShell stays as ADR 0039 has it.
4. **Lines end with LF.** awk and jq write CRLF on Windows by themselves. No script that was written for bash expects it, and `[ "$(jq -r .tool_name)" = Bash ]` would be false for ever. Both are changed (`native/coy-shell/patches`) and built from their sources, held to a commit or a hash (`scripts/shell/tools.mjs`). Two builds give the same files.
5. **A suite chooses, not a feeling.** All candidates are young. Some 70 cases run on a real Windows beside Git Bash (`scripts/shell`), and each new version of a program has to pass them. A release starts the packed core and has it run a hook for bash.

## Agents' commands run in it, if the person wants so (2026-12-29)

The owner asked that the person can choose the agents' shell and that the prompt follows. Models write Bash more surely than PowerShell.

1. **A choice in the settings, and PowerShell stays the default** (until 2027-01-01, see below)**.** The setting takes the word `coy-bash` beside the path of a PowerShell. Another `bash.exe` is refused, as by decision 3. So the search for Git's bash is gone too, which upstream had for models that call their tool `bash`.
2. **A conversation keeps the shell that it has begun with,** and its agents have the same. The kind is written into the conversation when its first prompt is made. The prompt, the description of the tool, the guards, the rules for commands (ADR 0031) and the program all follow this one value. A click in the settings would otherwise change the front of a running conversation, and all of its cached prompt would be paid for again. A conversation from before has PowerShell. A rule that forbids a command is read as both shells would read it, because a person has one list for all conversations and a rule with PowerShell's backtick is none to Bash. A rule that allows one counts as the conversation's own shell reads it.
3. **`npm` finds `npm.cmd`.** Bash asks `command_not_found_handle` for a name that it does not find, and Coy's looks for `.cmd` and `.bat`. Bash does not ask for a name with a slash. So each path that a script calls, `./gradlew` for one, gets a function with that name. All of it is in a variable beside the script: the script stays as the model wrote it, and an error names its line. A name that is put together from variables, or one with a blank in it, needs its ending.
4. **What is no UTF-8 is read in the code page of the computer,** line by line, as with PowerShell. `ipconfig` writes so in a Korean Windows.
5. **A release has an agent do it.** `scripts/check-bundle-shell.mjs` starts the packed core on a real Windows and runs what agents write, in both shells, and changes the setting in between. It then runs a command in each program that the core has told the phone of (ADR 0042).

The words that the model reads are nearly the same number: the description and the arguments of the tool take 2,334 characters for PowerShell and 2,226 for this shell.

## Each program gets the arguments that are right for it (2026-12-31)

The owner asked for the two known limits to go: `/api/v1` became a path, and tools such as perl were missing. The first turned out to be worse than known. unabashed copies what Git Bash does, and there `grep`, `sed`, `awk`, `cut` and `tr` are programs of MSYS, whose arguments stay as they are. Coy's are programs of Windows, so theirs were converted: `sed '/mid/d'` and `cut -d/` failed, and `grep /api/v1` looked for another text, found nothing and said nothing. All of it works in Git Bash, so this was a loss for whoever came from there.

1. **Coy's own tools take their arguments as they are typed.** They find `/tmp`, `/c/x` and `/usr/bin` themselves. WinuxCmd can do that once `WINUXSH_ROOT` names the root of the shell, and bash now sets it. awk and jq learned it here. A command that an awk program runs goes to Coy's bash as well.
2. **Any other program gets a path converted if the path has a place on Windows:** on a drive that exists (`/c/x`, not `/c`, which is a switch), below `/tmp`, or `/dev/null`. The rest stays, `/api/v1`, `/F`, `/CN=x` and `/bin/sh` for a container too. Git Bash converts everything that begins with a slash. In a list such as `/c/x:/work` the part that has a place is converted and the colon stays, as `docker -v` needs it.
3. **What another tool starts is treated alike.** `env`, `nice`, `nohup`, `stdbuf` and `timeout` get their arguments converted for the program that they start. `xargs` and `find -exec` add some later, so they start a program that is not Coy's through bash.
4. **`/tmp` is one folder.** WinuxCmd takes `TMPDIR` for it, bash what `TEMP` was at its start. A script that sets `TMPDIR` would write `/tmp/x` and not find it, so the tools get that variable only if they make files there, print it or hand it on.
5. **What bash has built in is there as a program too:** `true`, `false`, `test`, `[` and `kill`, for `find -exec` and `xargs`.

The rules are built in only with `-DCOYARGS=1`, so that unabashed's own tests still say what they said. The cases of the suite run in a real Bash on Linux, in Coy's on Windows and in Git Bash beside it.

## Tools that only Git Bash had (2026-12-31)

A list of what Git Bash has and this shell had not came down to four things that scripts and models use: perl, gzip with its relatives, zip and unzip, and `iconv`. openssl is left for later.

1. **perl is perl.** Models reach for `perl -0pi -e` when an edit spans several lines, and no lookalike would take what they write. It is Perl 5.42.2, built from its source with MinGW (`native/coy-shell/perl`) as one program, with the 220 modules that scripts use most and without their documentation, 17 MB in all. The usual builds for Windows bring a compiler along, write CRLF and give commands to `cmd`.
2. **It is changed so that it fits this shell.** It writes LF, takes names and text as UTF-8, finds `/tmp`, `/c/x` and `/usr/bin` itself, and gives a command that is one string to Coy's bash. Its locale comes from the environment, as in Git Bash, and one that Windows does not have, such as `C.UTF-8`, is `C`: otherwise perl warned at each start, and dates came out in the language of Windows.
3. **Its source goes with each release.** Perl is under the GPL or the Artistic License, and Coy takes the latter. Whoever passes on a changed perl under it says so in each changed file, makes the changes public and passes on the source with them (its clauses 3a and 4b). So the changes are here and marked, `licenses/perl` in the shell says what this is, and `coy-perl-source.tar.gz` stands beside the archives on the release page. Perl stays a program and a folder of its own: nothing of Coy is linked with it.
4. **The archives and iconv are one small program in Go** (`native/coy-shell/unixtools`), 3.4 MB under nine names. Go's own library reads and writes these formats, and golang.org/x/text knows the encodings, the Korean ones among them. The usual ones are under the GPL (gzip) or would each need a port. `unzip` writes nothing outside of the folder that it was given, whatever the names in an archive say.
5. **`tar` is that of Windows,** which has one since 2018.

## The default for agents' commands (2027-01-01)

The owner has made this shell the default. The two limits that spoke against it are gone since the day before.

1. **It is for those who have chosen nothing.** "Chosen automatically" means Coy's bash now. Whoever has chosen a PowerShell keeps it, and so does a computer whose `COY_SHELL` names one.
2. **No conversation changes its shell.** Those that have begun with PowerShell go on with it, as decision 2 above has it. New ones begin with Bash, those of automations and bots among them.
3. **Where it does not run, PowerShell is there.** The core starts the shell once beside its own start. If that fails, because a program without a signature is held back for one, new conversations get PowerShell until Coy starts again, and the log says why. Nobody has to find that out in a conversation that cannot run a command.

## What an agent's log showed (2027-01-01)

With the default the owner handed over the log of an agent that had worked in this shell on their computer. Four things in it were looked into.

1. **`git show origin/main:.github/x` failed.** The colon and the point after it made a list of paths out of the argument, as in Git Bash, and git was given `origin\main;.github\x`. An argument without a single path that has a place on Windows is no list now and stays as it was typed. `/c/x:/c/y` is one still. The same holds for an environment variable, save `PATH` and the others that are known by name.
2. **The agent then put `MSYS_NO_PATHCONV=1` before everything,** and a program of Windows was given `/tmp/x` and made `C:\tmp\x` of it. The switch stays, because that is what it is for: a path that is meant for a container. What the model is told of this shell says that it is not needed.
3. **`grep 'x$'` found nothing in a file with Windows line ends, and said nothing.** In Git Bash it finds the line, since its grep and sed leave out the CR, and Coy's awk does so as well. WinuxCmd's did not. Its Rust source is changed for that, and `grep` and `sed` are built here from it as a program of their own, 1.5 MB. Whoever names the CR gets the bytes, so `sed 's/\r$//'` does what it did. `sed -i` leaves each line the end that it had, where Git Bash writes LF.
4. **Coy warned of a process that `gh api` had left running.** It was there: gh sends its telemetry from a process that it starts as it ends. A command that puts nothing into the background itself has two seconds for that before Coy warns.

## What an agent found after a day of work (2027-01-02)

The owner asked an agent that had worked in this shell for a whole day what had been in its way. Three things were.

1. **A line of Korean came out as other characters.** `cut -c1-260` counts bytes and had cut the line inside of a character. That line was then no UTF-8, so it was read in the code page of the computer (decision 4 on agents' commands), and all of it was wrong and not its last character alone. A stream that began with such a line stayed so to its end. Where the code page is one of double bytes, a line is UTF-8 now too if it is so but for a character cut at either end, and has two whole characters of three bytes. An exhaustive search of the byte pairs found no text of everyday characters in the Korean, Japanese or Chinese pages that looks like that. In a page of single bytes there is some, such as "Ответов: 2" in CP866, and nothing has changed there.
2. **`du` took 40 seconds for a folder that `find` went through in a tenth of one.** WinuxCmd's `du` opens each file for reading to learn whether it has met it under another name, and Microsoft Defender reads a file before it lets somebody open it so. To know a file takes no right to its contents. `du` is changed for that and is now in the program that has `grep` and `sed`: 12,000 files take half a second, and the numbers are the same. `stat` did the same and took 2.3 seconds for 400 files that had not been read yet, so it went the same way. For a file that another program had open for itself alone it answered one link and the number 0, and answers the right ones now.
3. **A long script was refused and nothing said for what.** A command that is never run (`hard-block`) was refused with the name of the rule alone. The refusal names the part of the command that it is about, as those of the other rules do.

## Considered

- **niubash** (MIT, with the same tools): one case fewer, a report about 32 GB of memory that is still open, and it brings gawk and Git under the GPL, which would have to be taken out.
- **BusyBox for Windows:** under the GPL, and its shell has no arrays. 28 of the 44 cases that need no Windows fail.
- **brush and gosh** (MIT, BSD): no signal traps or no process substitution yet.
- **Writing one:** years of work to arrive where these are.

## Consequences

What `which bash` prints, `/usr/bin/bash`, means nothing to a program of Windows and is not converted: `cygpath -w` gives the path that it can open. In a hook `tool` does not find `tool.cmd`. A hook that relies on a program which only Git Bash has, `openssl` for one, does not find it here.

unabashed is two months old, and most of its commits were written with an AI. The suite is what we go by. Should it fail us, only the program behind `bash.exe` has to be another one.

Whether Microsoft Defender objects to unsigned programs like these is not known: its live protection is off on the computers that build Coy.
