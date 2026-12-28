---
status: accepted (2026-12-20)
---

# Coy is a separate product that installs beside Mixdog

Renaming strings alone would leave Coy updating itself into Mixdog (the core polls npm `mixdog/latest` and downloads from `tribgames/mixdog` releases, which 39 non-test files hardcode) and attaching to an installed Mixdog's daemon through the shared discovery folder, locks and keychain service. Coy therefore collects every user-visible identity into one **Brand** module and changes them together, in this order: the update source first, then the shared identities, then a data import, while internal crate names follow a separate policy.

## Decisions

1. **Update source:** `115dkk/coy` releases; the npm name `coy` is taken, so a scoped name such as `@115dkk/coy` is checked at publication.
2. **Shared identities move together:** binaries `coy`, `coyd`, `coy-askpass`; data folder `~/.coy`; environment prefix `COY_`; keychain service `coy`; discovery folder `$TMPDIR/coy-<uid>`; lock folders; URL schemes `coy://` and `coy-media://`. `MIXDOG_*` variables are not read as fallbacks, so both products can run side by side.
3. **Data import by copy:** on first run Coy offers to import `~/.mixdog`, copying through a new step in the existing `mixdog-migrate` framework (journaled, resumable). It never moves Mixdog's data. A project's `.mixdog/` folder is read only when `.coy/` is absent and is never modified.
4. **Internal names:** Apache-2.0 §6 only forces user-facing names. Crate and folder names (`mixdog-*`) stay until a scripted rename driven by one mapping table, which can also rewrite upstream patches so cherry-picks keep working. The rename runs once upstream has been dormant for months or nothing is left to pick.

## Consequences

The roughly 590 scattered `MIXDOG_*` names and at least five `env_flag` helpers collapse into one Brand accessor while the prefix changes. The upstream Google OAuth client, signing certificates and self-hosted runners compiled into or used by today's build must be replaced; that work belongs to the release and CI design.

## Amended during implementation (2026-12-21)

The first step, the update source and the other upstream sources, is in. What it settled:

- **The Brand module** is the crate `mixdog-brand`. It holds the product name, the repository `115dkk/coy` and the addresses built from it (home page, issues, releases, the release listing of the GitHub API) and the user agent `coy/<version>`. The shared identities join it in the second step.
- **No updater.** Coy ships archives (ADR 0014), so the core never installs a version. Its check reads the release listing of `115dkk/coy`, takes the greatest `v<semver>` tag that is not a draft (pre-releases count, since every release is one) and compares it with the program's own version, not with a `package.json` beside the program, which an archive does not have. Where a version would be installed, the core says where to download it. The npm installer is deleted: it installed the npm package `mixdog`, which is upstream Mixdog.
- **No server of the upstream developer by default.** The relay address defaulted to upstream's relay (`wss://192-255-139-161.sslip.io`) for phone pairing, the webhook tunnel and feedback. Now only an address the person names in the relay variable enables a relay, as ADR 0003's standalone relay. Without one, feedback points to a new GitHub issue.
- **SSH server bundles** come from `115dkk/coy` releases. None carries them yet; the release workflow adds them, and until then an install over SSH fails as for any missing asset.
- **Upstream named to other services** now names Coy: the repository a person may star on GitHub, OpenRouter's attribution headers and the contact of the PC's Web Push identity.
- **Still upstream's, on purpose:** the Postgres runtime and the voice runtime (ffmpeg and whisper-server) the core downloads are upstream release assets pinned by SHA-256. They are third-party programs that read none of Coy's names, and they move to assets Coy's release workflow builds, with the release work. This step also left the graph, patch and spawn helpers downloading from upstream; the second step stops that.
- **The Google OAuth client:** Coy's CI holds no Google client secrets, so Coy builds embed no client and the built-in Google sign-in is unavailable. A person's own client still works.

## Amended: the second step, the shared identities (2026-12-21)

- **A mapping table, not an accessor.** The names stay literal in the code. `scripts/brand/identities.json` lists every `MIXDOG_` name with who reads it, plus the literal patterns (the data folder, `mixdogd`, the git refs and the desktop identifiers), and `scripts/brand/apply.mjs --write` applies it. The same table can map an upstream tree before a merge, which a hand-written accessor could not. CI's first job runs `--check` on every pull request: it fails on a name the table maps, on a `MIXDOG_` name it has not classified and on a bare prefix. A line marked `brand-keep` is left alone. Only names built at run time go through the crate (`ENV_PREFIX` and the folder and program constants).
- **Environment.** Settings and the variables Coy's own programs pass each other get `COY_` (418 names). Switches only tests, CI and developer scripts read keep `MIXDOG_` (154), so a test and the job that sets its switch cannot drift apart; decision 4 renames them with the internal names. Nothing falls back to a `MIXDOG_` name.
- **Folders.** The data folder is `~/.coy`, with no fallback; the import copies Mixdog's. A project's folder is `.coy/`, read per entry: `.coy/<entry>` when it exists, else `.mixdog/<entry>`. Writes go only to `.coy/`. This refines decision 3, which read `.mixdog/` only while `.coy/` was absent, so the first file Coy wrote would have hidden every setting kept in `.mixdog/`. At the home folder `.mixdog` is Mixdog's data folder and is never read as a project's.
- **Run-time places.** The discovery folder is `$TMPDIR/coy-<uid>`, and the lock folders are `~/.coy/locks` and `%LOCALAPPDATA%\coy\locks`. Temp and runtime roots, the askpass pipes, the Windows mutexes, events and service of the secure desktop, the uinput rules and the keychain service (`coy`) all carry Coy's name. The shared discovery root of older Mixdog versions is no longer probed.
- **Git.** The refs Coy writes into a person's repository live under `refs/coy/`: the carry commits, the bases of isolated sessions, recovered commits and review pins. Its worktree lock reason starts with `coy session=`. The isolated-session cleanup used to list `refs/mixdog/isolated/` and delete every ref it did not know, which would have deleted the bases of an installed Mixdog working in the same repository.
- **Desktop identifiers** use the project's own namespace, `io.github._115dkk.coy` (a D-Bus name element may not start with a digit, hence the underscore). The AppUserModelID is `io.github._115dkk.coy.desktop`, and the GNOME extension is `coy-windows@115dkk.github.io`, exporting `io.github._115dkk.coy.Windows`.
- **Programs.** The programs are `coy`, `coyd` and `coy-askpass`. Their Cargo packages keep their names.
- **Helpers Coy builds, only.** The core no longer downloads or runs the graph, patch or spawn helpers upstream built, because their environment names changed and upstream's graph helper falls back to `%USERPROFILE%\.mixdog\data` on Windows. A helper now comes from its override variable (`COY_GRAPH_BIN`) or the program's own `native-tools/` folder, and the pre-release archive is to carry helpers Coy's own workflow builds. Until it does, a feature that needs one reports it missing.
- **Left as they are.**
  - Fixed ports: the OAuth callbacks (54545, 1455, 51121, 56121, 59653 and 5959) and the channel default (3333). A sign-in in both products at the same moment would contend for a callback port. Postgres (from 55432) and whisper (8771) look further when theirs is taken.
  - Until a later step, Mixdog's name stays in the text people read and in the identifiers other programs receive: the MCP server name, ACP client info, agent and tool prefixes, provider identifiers and user agents.
- **Checked beside a running Mixdog.** A build from before this step stood in for an installed Mixdog and kept running. Coy's whole process tree ran under `strace` and touched no path in that build's data and discovery folders. It made no connection to its daemon, which was still up afterwards.

## Amended: the import (2026-12-21)

Decision 3 said the import would be a new step of the mixdog-migrate framework. That framework upgrades a folder in place and disposes of its sources, finishes once per folder and has a frozen manifest format, so the import is a step of its own instead: `coyd import-mixdog` copies a quiet Mixdog folder into an empty Coy folder with its own journal (ADR 0016).

## Amended: the name that people read (2026-12-22)

What the second step left in the text people read names Coy now. A sign-in used to end with "return to Mixdog", and the model was told "You are Mixdog".

- **The same table.** Three rules in `scripts/brand/identities.json` map the word in every string, rule file and tool definition, and CI's `--check` keeps it from coming back with a merge. They leave lines that are only a comment alone, because a comment may speak of the program Coy comes from, and they do not run over the import, the documentation, the desktop's own sources and generated files. A line that means Mixdog elsewhere is marked `brand-keep`.
- **The desktop's catalogs** stay as upstream wrote them, so that a merge does not conflict in eleven files. `coy-i18n` renames them when it loads them, with the endings Korean needs. The strings only Coy has are not renamed: they name Mixdog where they mean it.
- **Documents.** Authors, themes, tables and shapes that Coy writes into a document carry Coy's name.
- **A text that is read back is looked up under both names.** Earlier builds of Coy, and Mixdog, wrote the old one: the files of Antigravity's model probes, the ssh configs left by an earlier process, the list templates of a Word document and the decorations of a presentation. The tests do not show such a place, because the table maps their expectations too. Whoever adds a rule reads its changes for a name that something compares.
- **Still Mixdog's:** `Copyright (C) Mixdog` in the properties of the programs, and the identifiers other programs send or receive: the MCP server name `mixdog` and the tool prefix made of it, the client names (`Mixdog App`, `Mixdog Desktop`), HTTP headers, provider ids, `mixdog-config.json` and the crate names.
- **The client's name (2026-12-27).** An MCP server and an ACP agent that Coy connects are told `coy`, as the sign-in with such a server already was. The rule `client-name` maps it.
