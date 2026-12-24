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
3. **An update is taken only if this repository's release workflow made it.** The workflow attests each archive (GitHub's artifact attestations: a certificate for the run, kept in a public log, with no key of ours to lose or leak). Coy checks the certificate's identity (`115dkk/Coy`, `release.yml`, `main`) and the digest before it unpacks, with roots that it carries. The name of the archive, with its version, is part of what is attested, so an older archive cannot be passed off as a new one. If the check fails, nothing is unpacked, and Coy says where to get it by hand. `SHA256SUMS` alone is no proof: whoever can change the archive can change the sums.
4. **It downloads by itself and changes when it suits the person.** Coy looks after its start and every few hours, downloads in the background, and shows one quiet line. The change happens at the next start, or when the person presses the button. A running turn is never interrupted. Settings has: by itself (the default), only tell me, never. The only address asked is GitHub's.
5. **Which releases a person gets** follows what they run: a pre-release leads to the next pre-release and to a stable version, a stable version only to stable ones.
6. **The installer is the same code.** `coy-setup` unpacks its version as an update would, makes the shortcut and the entry in "Installed apps", and takes both away again. It never touches `~/.coy` unless the person ticks that box. The archives stay for those who want them, and a Coy started from an unpacked archive only tells of a new version.
7. **What a version wrote, the next one reads.** Before the first stable release, and not earlier, CI gets a set of data folders, one written by each released version, and opens each with the new one. A change of a format needs a step that carries the old one over and a copy from before it, which is also what makes decision 2 safe. The check runs on merges from upstream as well.

## Considered

- **Velopack.** Close to what is needed and written in Rust. It replaces a single `current` folder and may end other programs that run from it, which would kill the core in the middle of a turn. It checks a package against a digest from the same feed, not against a signature.
- **cargo-packager with its updater.** Checks a signature made with a key of ours. The key would lie in the repository's secrets, and with a lost key no installed Coy could ever be updated again. It remains the way out if decision 3 fails.
- **An installer that replaces files in place (NSIS, Inno Setup).** People report failed updates of editors that do so, when a program of theirs still runs in the folder. For us that is the usual state.

## To be found out in the first slice

- What an old Coy does when the roots it carries have been replaced meanwhile. The rest of decision 3 has been tried (2026-12-24) with `sigstore-verify` 0.18 and an attestation that another project's GitHub workflow made. Without any network it takes the true file in about 1 ms and refuses one with a changed bit, another repository, branch or workflow, and another issuer. A program that does only this has 5.1 MB, with 95 crates.
- What Windows' SmartScreen and Defender say about a program that Coy itself downloaded and unpacked.
- Whether the rights of a firewall rule and of a "start with Windows" entry, which hold the program's path, survive a new folder. If not, they belong to the small program.
- Whether settings of today can be read after going back one version.
