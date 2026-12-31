---
status: proposed (2026-12-24). The owner asked for an installer, automatic updates and a guard against breaking changes; how they are made is open to what the first slice shows
---

# Coy installs each version in a folder of its own, and switches to it

Today a person downloads an archive, unpacks it into a new folder and starts the program there, for every pre-release. The owner asked on 2026-12-24 for an installer and for automatic updates, and for a way to keep Coy from breaking what people have, as upstream does without warning.

## What there is to respect

- **Nothing is signed.** Windows accepts only bought certificates or SignPath's, and the owner decided to ship without them for now. So Windows cannot tell a true Coy from a false one, and Coy has to do it.
- **The core outlives the window.** A turn goes on when the window is closed. Programs in the folder are therefore in use at any time, and Windows does not let a running program be replaced.
- **Desktop, core and engine belong together.** The core takes only a client of its own version, so they are replaced as one. The desktop already knows what to do with an older core: it lets it finish its work and then ends it.
- **No administrator.** A person at a computer that is not theirs, or at work, can install Coy.

## Decisions

1. **A folder for each version.** `%LOCALAPPDATA%\Programs\Coy\versions\<version>\` holds what the archive holds today. One small program beside `versions`, the only one a shortcut points to, starts the version that a file names as the current one. An update unpacks the new folder next to the old one and then changes that file. No running program is replaced and no core is killed. On Linux the same lies under `~/.local/share/coy`.
2. **The version before stays** until the new one has started, reached its core and run for a day. If a new version does not get that far twice in a row, the small program starts the one before and says so. A person can go back by hand in Settings.
3. **An update is taken only if this repository's release workflow made it.** The workflow attests each archive (GitHub's artifact attestations: a certificate for the run, kept in a public log, with no key of ours to lose or leak). Coy checks the certificate's identity (`115dkk/Coy`, `release.yml`, `main`), GitHub's number of the repository, which nobody gets who takes over the name one day, and the digest before it unpacks, with roots that it carries. The name of the archive, with its version, is part of what is attested, so an older archive cannot be passed off as a new one. If the check fails, nothing is unpacked, and Coy says where to get it by hand. `SHA256SUMS` alone is no proof: whoever can change the archive can change the sums.
4. **It downloads by itself and changes when it suits the person.** Coy looks after its start and every few hours, downloads in the background, and shows one quiet mark. By itself it downloads once a day at most, since there are days with eight pre-releases of 120 to 200 MB; whoever wants the newest at once asks for it by hand. The change happens at the next start, or when the person presses the button. A running turn is never interrupted. Settings has: by itself (the default), only tell me, never. The only address asked is GitHub's. A press on a paired phone counts as one at the computer since [ADR 0058](0058-a-phone-updates-the-computers-coy.md).
5. **Which releases a person gets** follows what they run: a pre-release leads to the next pre-release and to a stable version, a stable version only to stable ones. Every version below 1.0.0 counts as a pre-release, whether its number has a `-pre` or not (ADR 0014, amended 2026-12-25).
6. **The installer is the same code.** `coy-setup` unpacks its version as an update would, makes the shortcut and the entry in "Installed apps", and takes both away again. It never touches `~/.coy` unless the person ticks that box. The archives stay for those who want them, and a Coy started from an unpacked archive only tells of a new version.
7. **What a version wrote, the next one reads.** Before the first stable release, and not earlier, CI gets a set of data folders, one written by each released version, and opens each with the new one. A change of a format needs a step that carries the old one over and a copy from before it, which is also what makes decision 2 safe. The check runs on merges from upstream as well.

## Considered

- **Velopack.** Close to what is needed and written in Rust. It replaces a single `current` folder and may end other programs that run from it, which would kill the core in the middle of a turn. It checks a package against a digest from the same feed, not against a signature.
- **cargo-packager with its updater.** Checks a signature made with a key of ours. The key would lie in the repository's secrets, and with a lost key no installed Coy could ever be updated again. It remains the way out if decision 3 fails.
- **An installer that replaces files in place (NSIS, Inno Setup).** People report failed updates of editors that do so, when a program of theirs still runs in the folder. For us that is the usual state.

## Found in the first slice (2026-12-24)

`native/install` went from pre.22 to the real pre.23 on Linux: 4.5 s in a data centre with 10 MB of memory, and on from 40 % after it was broken off.

- **The check needs no network** and takes the true file in about 1 ms (`sigstore-verify` 0.18). It refuses one with a changed bit, another repository, branch or workflow, and another issuer.
- **An old Coy outlives its roots only until they change.** The certificate authority that it carries ends in October 2031, and GitHub may move its attestations to a log that is not among them. Such a Coy takes nothing more and says where to get it by hand.
- **The repository must not be deleted and made again.** It would get another number, and every installed Coy would stop to update.
- **What cannot be seen offline:** whoever answers for GitHub can hold a new version back, or offer a true one that was withdrawn.
- **A desktop that hangs keeps the starter from going back**, since it takes a process that runs for one on its way. So the desktop ends by itself when it gets stuck at its start.

## Found with the setup (2026-12-24)

`coy-setup` installed the real pre.23 on Linux in 6 s, went on from 81 MB after it was broken off, and removed Coy with its core while both ran.

- **Windows has no `VCRUNTIME140.dll` by itself.** The setup and the starter carry the C library. The programs of pre.23 do not, and the engine wants `MSVCP140.dll` as well: on a computer where nobody has installed Microsoft's redistributable, Coy is installed and does not start. The bundle has all of it since, and a release fails when a program lacks a library that Windows does not bring.
- **The version under "Installed apps"** would grow old, since Coy updates itself without the setup. The version that arrives writes it there. Chrome, Squirrel and Velopack do so with each update.
- **The copy of the setup in the home would grow old as well,** and "Installed apps" has it repair Coy. Found on 2026-12-26: the setups up to 0.1.0-pre.28 look for the next stable version when 0.2.0 or a later one is there, find none, and end. So tidying up replaces the copy with the setup of the version that runs, once that has arrived. The starter stays the one of the setup that a person ran last.
- **A program that removes itself.** Windows deletes no program that runs, and winget waits for the one that it started. So the program moves its own file out of the home, deletes the home, and ends with a number that is true. A copy deletes that file, and Windows the copy, as rustup does it.
- **GitHub answers an address sixty times an hour**, and an Internet café has one. Then the setup puts in its own version, which it finds without asking for the list.
- **The entry goes after the versions**, not before them. If removing breaks off, it can be begun again from "Installed apps".

## Found with the desktop (2026-12-24)

- **A second window stays with the version that runs.** The core takes only a desktop of its own version, so whoever starts Coy while a window is open or a task runs gets another window of the running version, also when a newer one is ready. An older core that nobody uses any more, as when it only waits for a phone, finishes what it does and is replaced without a question.
- **What counts as arrived.** Only a core that has taken the desktop. A core that cannot be started, or ends while it starts, counts against a version that has never worked on this computer. Everything else says nothing about the version: a core that is slow or waits for a decision, another Coy in the way, a window that was closed before the core could answer.
- **A desktop without a window ends after three minutes**, not counting the time that the computer sleeps.
- **The core no longer asks GitHub at its start** when the desktop starts it, which was one more question at each start.
- **After going back, a version between the two can come.** Whoever goes back from the third to the first gets the second as an update, if it was released with a proof.

## For all accounts of a computer (2026-12-25)

The owner asked for it after the first installation, and for a way into the installed folder, since Windows hides `AppData`. It is a choice in the setup. "Only for me" stays the default, because it needs no administrator and updates without a question.

1. **It lies in `C:\Program Files\Coy`, on Linux in `/opt/coy`,** and nowhere else. That people cannot write there is what all of this rests on. The path comes from Windows itself and never from a variable, which a person's own settings can change.
2. **What each person's Coy writes lies with the person.** In the home for one account, `state.json` holds which version is current and also how the last starts went, which ones failed and whether the person went back. In a shared home it holds only what an administrator decides (`current`, `previous`, `made`, `setup`, `"shared": true`). The rest goes into `%LOCALAPPDATA%\Coy`, on Linux `~/.local/state/coy`: a state like today's, which begins anew whenever the shared home names another version than the one it was made for. So the starter and the desktop keep their rules, and one person's trouble with a version does not take it away from the others.
3. **One program changes a shared home: `coy-setup` with an administrator's rights,** and each version brings its own in its folder. A setup that is years old never has to understand a new release.
4. **An update is applied when a person presses the button, and never by itself.** The desktop looks and downloads as today, into the person's folder. The button starts the setup of the version that runs, and Windows asks. That question names an unknown publisher as long as nothing is signed. Whoever has no administrator's password is told once, quietly, that somebody else has to update, and works on.
5. **The program with the rights believes nothing that it is given.** It copies the archive and the proof out of the person's folder into the shared home first, proves the copy, refuses what is not newer than the current version, and only then unpacks. What a program of the person changes in their folder meanwhile changes nothing.
6. **The version before stays until the next update,** and not until a day has passed: nobody can say that it has worked for everybody. Programs of other accounts may run from any version, so tidying takes only folders from which nothing runs.
7. **The window that a person started never gets the rights.** It closes that person's Coy, starts the setup once more as an administrator, waits, starts Coy with the person's own rights, and takes away a Coy that was installed for this account alone, whose conversations and settings stay. The second program does the computer's part: the home, the entry for all, the common Start menu and desktop. Removing works the same way, and never touches the files of other people.
8. **Other people's programs cannot be asked to end.** An update does not need that. Repairing and removing say that another account uses Coy.

### Found with it (2026-12-25)

Tried on Linux in `/opt/coy` with two accounts, and on Windows' side with wine: the pages, the entry, the common folders, an update, and a program that removes itself from there.

- **For an update nothing is closed, and the desktop starts itself again.** Decision 7 has the window that a person started close their Coy. That holds for repairing, removing, and the Coy that gives way. An update replaces nothing that runs, and the desktop knows better than the setup when no task and no open question is in the way. So it starts the setup, waits for the number that this ends with, and then does what it does after any update. Whoever says no to Windows still has Coy open.
- **The same version can be another decision.** A repair, or Coy removed and installed again, names the version that was there before. What a person's part says of it is then about files that are gone, as that it does not start. So the shared home also says when it was switched to, and the part begins anew with that.
- **Whoever went back is offered what follows on the version of all accounts,** and not what lies between the two. Decision 5 would refuse that.
- **The program with the rights does not read its own file.** It lies in the downloads folder, where a program of the person can put another one in its place while it runs. The copy for removing would then be that one, and get an administrator's rights the next time. So the copy is the one that the version brought along, whose proof was looked at. A shared home takes no version without its setup.
- **A program that removes itself did it by way of the folder for temporary files.** That is the person's, also for a program with an administrator's rights, and a copy of the setup was started from there. For all accounts it goes on beside the home, where nobody else can write. What a window of the person's still holds after a minute, Windows deletes when it starts the next time.
- **Linux lets whoever can read a file lock it.** Nobody but root can open the locks of a shared home, or any account could keep it from being changed. On Windows everybody can hold a file in `C:\Program Files` open, and an update or a removal then breaks off and has to be tried again.
- **An `/opt/coy` that somebody else has made** is taken if it is empty, and then belongs to root. With files in it, or if others can write to it, it is refused.
- **On Linux the setup asks for the rights itself,** by `sudo` in a terminal and by `pkexec` where Coy has started it. Whoever runs it as root from the start gets the computer's part and nothing else: nobody knows whose Coy would have to give way.
- **Conversations are deleted only with a person's own rights.** `--with-data` is refused where an administrator's rights are there already.

### Found with the desktop there (2026-12-25)

Tried on Linux in `/opt/coy` by an ordinary account and by root. Desktop and setup were built for the trial, so that they trust a GitHub on the same computer and its proofs. A stand-in for `pkexec` gave the answers of a person.

- **What waits is a state of its own.** A version that is ready changes Coy at the next start. One that waits for an administrator does not, so the mark, the page About and the setting say what the system will ask and why. If another account has put a version in, that is ready, and nobody is asked anything.
- **While the setup works, the desktop downloads nothing.** A download begins by clearing the folder that the setup copies from.
- **Whoever has no administrator's rights is told once for each version.** `desktop.json` keeps for which one (`withoutRights`). The mark goes, and About keeps the button for somebody who comes by. Whoever closes the question is not taken for that: the button is there again.
- **A download that the setup cannot use is fetched again at once,** because the person has just asked for the version, and three times at most.
- **A press can find the work done.** Whatever number the setup ends with, Coy starts again if the version is there by then, since the person wanted it.
- **After the setup the person may be writing again.** The restart after it waits for that, too, besides tasks and open questions.
- **The way back stays until the next update,** and not for a day. It counts for one account, until the next version is there for all of them.

## The command `coy` in a terminal (2026-12-31)

The terminal program lay in the folder of each version, which stands on no path, so nobody could type its name.

1. **The home gets a second small program, `bin/coy`,** which starts `core/coy` of the current version. Its path stays the same when the version changes, as that of the starter does. It writes nothing into `state.json`: whether the desktop of a version works is not to be seen from a terminal.
2. **The setup makes the name known, and only when Coy is first installed.** Linux gets a link in `~/.local/bin` (`/usr/local/bin` for all accounts), Windows the folder `bin` at the end of the person's `Path` or the computer's. An update and a repair leave it as it is, so whoever has switched it off keeps it off. The switch is in Settings, General, and calls the setup of the running version.
3. **Another program with the name `coy` stays.** Then the command is off, and the switch says why.
4. **On Windows the small program waits for the terminal program and ends it with itself,** by a job that is closed with it. What the terminal program has started is not in the job: the core works for the desktop and the phone as well, and goes on when the terminal is closed.
5. **A command that cannot be made or taken away stops neither installing nor removing.** It is written to the log.

## To be found out next

- Whether Windows warns once more when the setup from the downloads folder starts itself as an administrator, and whether its question comes to the front.
- Whether that question comes to the front for an update, where the desktop starts the setup without a window and lets it come to the front (`AllowSetForegroundWindow`). Until that is known, the desktop says to look in the taskbar.
- What the question of Windows shows to somebody who is no administrator and types another account's password: the second program then speaks the language of that account.

- What Windows' SmartScreen and Defender say about a program that Coy itself downloaded and unpacked.
- An entry for "start with Windows" names the small program.
- The question of Windows' firewall after each update is answered by [ADR 0051](0051-the-phones-port-has-a-program-that-stays-where-it-is.md): the port has a program whose path stays the same.
- Whether settings of today can be read after going back one version.
