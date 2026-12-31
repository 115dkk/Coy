# Installing Coy and bringing it up to date

What stands behind [ADR 0028](../../docs/adr/0028-coy-installs-beside-its-older-version.md): installing Coy, and bringing it up to date. The desktop gives the second to a person (`../desktop/crates/coy-desktop/src/updates`).

- `crates/coy-home` is where an installed Coy lies and which of its versions is to be started: the folders, `state.json` and the locks. The other two and the desktop share it.
- `crates/coy-release` gets a newer version: which one comes next, the download, the check that Coy's release workflow made it, unpacking, switching, and taking the older ones away. It blocks, and belongs on a thread of its caller's.
- `crates/coy-start` is the program that a shortcut names. It is called `Coy` where it lies. It starts the version that `state.json` names, with the arguments that it was given.
- `crates/coy-setup` is the one file that a person downloads. It installs Coy for them alone or for all accounts, repairs it, and removes it again: with a dialog on Windows, and in a terminal on Linux.

`icon/` has Coy's icon, which is the phone's mark on its ground. `node icon/draw.mjs` draws `coy.ico` again.

## Try it

```sh
cargo run --release --example update -- /tmp/coy-trial 0.1.0-pre.22
cp target/release/coy-start /tmp/coy-trial/Coy
/tmp/coy-trial/Coy
```

`COY_UPDATE_STOPS_AT=40` ends the first program after 40 % of the download as a crash would. Started again, it goes on from there.

The setup, with a GitHub and a Coy that are made up, and with everything in one folder:

```sh
cargo build --examples && COY_TRIAL=/tmp/coy-trial cargo run --example trial
```

### With a desktop and a GitHub of one's own

A release that is newer than the desktop at hand does not exist, so a trial makes one: an archive as the release packs it, with a higher version, and a GitHub on this computer that has it, with its proof.

```sh
cargo run --release --features stand-in --example stand-in-github -- 1.5.9 coy-1.5.9-linux-x64.tar.gz /tmp/github.txt
COY_TRIAL_GITHUB=/tmp/github.txt /tmp/coy-trial/Coy
```

The desktop in the home has to be built with its feature `updates-trial` (`../desktop/crates/coy-desktop/src/updates/trial.rs`), and its version, like that of the core beside it, has to be the one of its folder (`scripts/set-core-version.mjs`). No release has either feature.

## The setup

```sh
cargo build --release --locked -p coy-start
COY_SETUP_STARTER=$PWD/target/release/coy-start COY_SETUP_TERMINAL=$PWD/target/release/coy-terminal cargo build --release --locked -p coy-setup
```

The starter is in it, and the one for the terminal. A setup that was built without one of them installs nothing and says so. Its version is that of the root `package.json`, which `scripts/set-core-version.mjs` sets. It puts in the newest version that somebody with its own version would be offered, and otherwise its own.

What it makes, all for this person alone unless they choose otherwise:

- the home with a version in it, the starter, a copy of itself for removing, and `setup-licenses.txt`;
- a shortcut in the Start menu, and one on the desktop for whoever wants it, with the id that the desktop gives its windows. On Linux it is an entry in `~/.local/share/applications`;
- `bin/coy`, which starts the terminal program of the current version, and the command `coy` for it: a link in `~/.local/bin`, or `bin` at the end of the person's `Path` on Windows. Only a first installation switches the command on;
- the entry under "Installed apps". Coy keeps the version there true ([`Home::arrived`](crates/coy-home/src/lib.rs)).

`crates/coy-setup/src/plan.rs` has all of it as one list, and removing takes away what is on it. What is in `~/.coy` stays unless the person ticks the box for it (`--with-data`): conversations and settings, and also the files of tasks that work in no project. A file that is not Coy's is never deleted, and nothing is installed into a folder with such files.

`coy-setup --command on`, `off` or `state` is how Coy's settings switch the command. `state` says `on`, `off` or `taken`, which is that another program has the name on Linux. That program is left alone.

### For all accounts

`--all-accounts`, or the second choice in the dialog, puts the same into `C:\Program Files\Coy` with the entry in `HKEY_LOCAL_MACHINE` and the common Start menu and desktop, or into `/opt/coy` and `/usr/share/applications`. As soon as there is one for all accounts, the setup is about that one. A copy that lies in a home is always about the home that it lies in.

Two programs do it (`crates/coy-setup/src/for_all.rs`). The one that a person starts never gets an administrator's rights. It starts itself once more as an administrator (Windows' question, `sudo` in a terminal, `pkexec` without one) with `--all-accounts --computers-part`, and waits for its exit code. What is a person's it does itself: it closes their Coy before a repair or a removal, takes away the Coy that was there for them alone, and with a removal their part of the shared home. The second program knows no person's folders at all (`Places::for_all`), so there is nothing of theirs that it could touch.

Whoever has the rights already, as with `--quiet` in the hands of an administrator, gets the computer's part and nothing else.

An update comes as `--all-accounts --take <folder>`. The setup of the version that runs copies the archive out of that folder, proves the copy and puts it in, if it is newer.

An archive for a shared home has to hold `coy-setup` (`coy-setup.exe`) at its top, beside `coy-desktop`. Without it the version is refused. The program for removing in the home is a copy of that one.

With `--quiet` it asks nothing and shows no window, for winget and for administrators. While Coy works on a task it then does nothing, unless `--end-work` allows it to stop that. How it went is the exit code, and none of these ever changes its meaning:

| Code | What it means                                                |
| ---- | ------------------------------------------------------------ |
| 0    | done                                                         |
| 2    | wrong arguments, or a question and no terminal to ask it in  |
| 3    | cancelled                                                    |
| 10   | GitHub cannot be reached                                     |
| 11   | GitHub takes no more questions from this address for an hour |
| 12   | the computer's clock is wrong                                |
| 13   | too little space                                             |
| 14   | the folder cannot be written to                              |
| 15   | another setup or an update is at it                          |
| 16   | the download was damaged                                     |
| 17   | nothing shows that the version comes from Coy                |
| 18   | this setup is too old for the version                        |
| 19   | GitHub has no version for it                                 |
| 20   | the folder has files that are not Coy's                      |
| 21   | Coy works on a task                                          |
| 22   | Coy did not close                                            |
| 23   | a file cannot be deleted                                     |
| 24   | Coy did not start                                            |
| 25   | the setup was built without a starter                        |
| 26   | it takes an administrator's rights, and there are none       |
| 27   | another account uses Coy                                     |

## What the desktop owes it

- [`Home::arrived`](crates/coy-home/src/lib.rs) from every process of the desktop that gets to where it is of use, also from one that only hands over to a window of its own version. Two starts in a row that end without it, and the starter goes back to the version before. So it is tried again when it could not be written down.
- [`Home::left_to_another`](crates/coy-home/src/lib.rs) from one that hands over to a window of another version, which is there when an update came while Coy was open. Such a start says nothing about the new version, and `arrived` would let its day begin before it ever ran.
- An end when it gets stuck. As long as a process runs that has not arrived, the starter takes it for one that is on its way, and does not go back.
- `Work::tidy` only after `arrived`.
- `window.lock` ([`Home::window_lock`](crates/coy-home/src/lib.rs)), held for reading by every window. Whoever wants to know whether one is open tries to have it alone. In a shared home each person has one of their own.
- In a shared home ([`Home::is_shared`](crates/coy-home/src/lib.rs)) the same calls only download. `Work::waiting` says which version is there and waits, `Home::put_in_for_all` gives the command that puts it in, and after exit code 0 the next start is of that version. Coy does not have to be closed for it, and starts itself again when nothing is in the way.
- It passes over arguments that it does not know. The starter puts `--fell-back-from <version>` before the others, and may start a version that is older than that argument.
- `coy-desktop` stays the name of its program at the top of the archive. The starter is older than the versions that it starts.

## `state.json`

Versions of different age read and write it, so each leaves what it does not know as it found it, and an entry never changes its meaning. What is new gets a name of its own.

| Entry      | What it says                                                                                                                                                                                                  |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `current`  | the version to be started                                                                                                                                                                                     |
| `previous` | the version before, for as long as there is a way back                                                                                                                                                        |
| `made`     | when the current one was made, by its proof, in seconds since 1970: a clock that shows less is wrong                                                                                                          |
| `arrived`  | `at`: when the current one first reached its core; `by`: the process that did so last                                                                                                                         |
| `starts`   | the processes that were started for the current one and have not arrived                                                                                                                                      |
| `failed`   | versions that nobody gets without asking: they did not arrive twice in a row, the person went back, or they had to be fetched a second time because their program was gone. The current one can be among them |
| `setup`    | the version of the setup that the starter and the program for removing Coy came with                                                                                                                          |
| `shared`   | `true` in the home of all accounts, which has only this, `current`, `previous`, `made`, `setup` and `switched`                                                                                                |
| `switched` | when an administrator put the current one in, in millionths of a second since 1970: the same version put in once more is another decision                                                                     |
| `for`      | in a person's part of a shared home: the `current` and `switched` that the rest was written for. Where the home says something else by now, the rest begins anew                                              |

## Tests

`cargo test` in this folder. The tests of `coy-release` run against a GitHub and a Sigstore on the same computer. Those have other roots, and the rules for addresses and proofs are the ones of the program. The real proof of v0.1.0-pre.23 is in `crates/coy-release/fixtures`; `the_real_archives_are_unpacked` wants its archives too and is run by hand.

`what_cannot_be_deleted_is_tried_again` tries nothing as root on Linux: run it as somebody else.

Most tests of `coy-setup` have a system of their own, made of files (`examples/stand_in`), and run anywhere. Those in `crates/coy-setup/tests` start it as a program, with the system's real shortcuts, entry and processes, in a folder and a key of the registry of their own. On Windows one of them shows every page of the dialog and leaves a picture of each in `target/tmp/pages`.

`crates/coy-setup/tests/real.rs` installs Coy for all accounts where it really goes, updates and removes it. It does so on GitHub's Windows only, where the account is an administrator and is asked nothing. On a computer that one throws away `COY_TRIAL_REAL=1` has `examples/trial` do the same.

What takes a second person has to be tried with a second account. On Windows: `net user coytry <password> /add`, then `Start-Process -Credential` with `-LoadUserProfile`, from a folder that this account can read. That gives programs of another account for exit code 27, an account without rights for 26, and a second part of the shared home. Afterwards `net user coytry /delete`. The question for the rights needs a desktop with a person at it. On Linux `useradd` and `setpriv --reuid` do the same.
