---
status: accepted (2026-12-20), amended (2026-12-22, 2026-12-25, 2026-12-31)
---

# CI runs on hosted Linux and Windows runners, and every release is a pre-release

The upstream CI (27 workflows, about 13,000 lines, with about 21,500 lines of scripts beside them) served Mixdog's release model: an Electron desktop for five targets, an npm package, a relay deployment, iOS TestFlight and Android releases, the upstream author's own runners (PCs and Macs), and signing with the upstream's certificates. Coy has none of that: the desktop moves to GPUI (ADR 0001), the relay goes (ADR 0003), the product is separate from Mixdog (ADR 0007), and the self-hosted runners and secrets were never Coy's. Coy therefore replaces the CI instead of pruning it, keeping the parts that test the kept Rust core and Node sidecar.

## Decisions

1. **Runners:** GitHub-hosted only (`ubuntu-22.04`, `windows-2022`). The repository is public, so hosted minutes cost nothing; wall time is the only cost.
2. **Systems:** Linux and Windows, the desktop's platforms (ADR 0001). No macOS job.
3. **The gate, `ci.yml`:**
   - A pull request runs the lanes its change can affect. The Rust core is tested on Linux for the crates the change touches and the crates that depend on them (`scripts/ci/core-select.mjs`), and linted with clippy on Linux and Windows.
   - A push to main is the full gate: every lane, every crate, the core tested on Linux and Windows. It also refreshes the dependency caches pull requests restore.
   - `complete` is the one check a merge needs.
   - Kept from upstream: crate selection, the nextest archive with test legs, the Postgres profiles, doctests, the root Node lane, and the native tools' lanes (spawn, patch, graph, secure desktop, computer use backend).
   - Dropped: the coverage reconciliation and source inventory (they proved that a release for five targets had run every leg everywhere; the job graph of `complete` and the reviewed-skip check are enough for one owner), the release-commit proof, the shipped-program job (`core-real`), the Windows dev daemon job, and everything macOS or self-hosted.
4. **Releases, `release.yml`:** pre-releases only.
   - A pre-release tag (`vX.Y.Z-pre.N`, a semver pre-release) or a manual run naming one runs the full gate for the tagged commit, builds Linux x64 and Windows x64 on hosted runners, packs one archive per platform with `SHA256SUMS`, and publishes a GitHub pre-release that is never marked latest.
   - No npm publication, no bot commit to main (the version is stamped in the build checkout only), and no signing yet.
   - A pull request that touches the workflow or what it runs rehearses the build and the packing and publishes nothing.
   - Pushing a pre-release tag is a publication, so it is the owner's decision.
5. **What a pre-release carries for now:** the core's three programs (`mixdogd`, `mixdog`, `mixdog-askpass`) and the Office templates the core reads beside `mixdogd`.
   - Not an npm package: its name `mixdog` would replace an installed Mixdog (ADR 0007).
   - The core never updates itself, because its updater treats an install outside `node_modules` as a development install. Since ADR 0028 the desktop does it, for a Coy that the setup installed.
   - The GPUI desktop and the spike programs join the build matrix as they exist.
6. **Upstream assets:** the Postgres runtime that `core-pg` tests with is the upstream release asset named in `src/runtime/memory/data/runtime-manifest.json`, pinned by SHA-256. Tests keep using it until Coy builds its own runtime as part of the Brand move.
7. **Dependency audit:** the root npm production dependencies and every `Cargo.lock`, weekly and on lockfile changes. Dependabot covers the root npm manifest, `packages/protocol-client`, the Cargo workspaces and the actions.

## Considered options

- **Prune the upstream gate in place:** its own tests pin its expressions, and its inventory demands evidence from every lane, so each removed lane forces edits through the coverage scripts, and the result would still carry the self-hosted and macOS branches.
- **Self-hosted runners:** Coy has none. The owner's PCs are for the spikes that need a display, an IME or Windows (ADR 0001).
- **An npm package now:** blocked by the name collision until the rename.

## Consequences

- A Windows-only failure in a crate's tests shows on main's full gate, not on the pull request, which only lints Windows. A hosted Windows build of every crate takes about 47 minutes.
- The Electron desktop, the relay and the Capacitor phone are no longer tested and leave the tree in the next change.
- Signing (Authenticode, and later Android) is decided when there is a desktop app to sign.
- When the GPUI desktop crates land, they get a lane in `ci.yml` and a row in the build matrix of `release.yml`.

## Amended: pull requests test Windows too (2026-12-21)

The owner asked for Windows in pull-request runs. `core-tests-windows` now tests the same selection as Linux on every pull request whose change reaches the Rust core, so a Windows-only failure shows before the merge instead of on main. A pull request that reaches every crate pays the 47-minute Windows build; most reach fewer. The hand-off scenarios stay with a build of every crate on Windows, because a pull request's selection may not hold mixdog-cli's coyd; `core-entry` runs them on Linux for a pull request, as before.

## Amended

Coy removed the npm installer and launcher, unused Node code, upstream publishing scripts, benchmark records and unused test corpora. The release packer still archives the three programs and Office templates. Benchmark tools remain available outside CI.

On pull requests the Node lanes follow the files their tests read. The slow lane no longer waits for a daemon build. Only selections containing `mixdog-entry` need the development daemon. The `packages` job alone runs the protocol client suite and follows the packages, their test loader and the root npm manifests. The full gate still runs every lane.

## Amended: the desktop ships with its core (2026-12-21)

A pre-release now leads with `coy-<version>-<platform>`: the desktop app `coy-desktop` with the core's archive unpacked under `core/`, where the app looks for `coyd`. The core accepts a client of its own version only, and the app compiles the root `package.json` version in, so `scripts/set-core-version.mjs` stamps that version too and both build jobs run it. A `bundle` job assembles the folder from the two jobs' artifacts and starts the packed app in a fresh home with `--smoke` (`scripts/check-desktop-bundle.mjs`): it passes only once the core the app started has accepted the app's `initialize`, which a version mismatch would refuse. The `coy-core` archives stay for terminal use, and the spikes stay until ADR 0001's measurements are done. Point 5's program names predate the rename: they are `coyd`, `coy` and `coy-askpass`.

The core archive also carries the native helpers the core runs, in `native-tools/` beside `coyd`, which is the core's package root when no JavaScript runtime is supplied: `mixdog-graph` (the code graph and tidy's structural rules) and `mixdog-computer` (Computer Use). Each is built from its own workspace with the repository toolchain, and each has its crate notice (`LICENSES/rust-crates-graph-NOTICE.txt`, `LICENSES/rust-crates-computer-NOTICE.txt`), checked in its CI lane. `mixdog-secure-desktop` stays out until remote access ships.

## Amended: the runtimes come from Coy's releases (2026-12-21)

The owner decided that the runtimes the core downloads come from Coy's releases. `runtime-mirror.yml`, run by hand, publishes the memory database (`runtime-v0.4.2`, PostgreSQL 16.4 with pgvector 0.8.2) and the voice tools (`voice-runtime-v1.10.2`, whisper.cpp's `whisper-server` and FFmpeg 6.1.1) as pre-releases of this repository that are never marked latest: each asset is copied byte for byte from the upstream release of the same tag and checked against the manifest's SHA-256 and size, and the voice release carries FFmpeg's signed source, since its builds are LGPL-2.1-or-later. The manifests name these releases, so the core and the `core-pg` lanes download from them, and point 6's upstream asset is no longer used. The voice models still come from Hugging Face.

## Amended: a run on main makes the tag (2026-12-21)

A pre-release is published by running `release.yml` by hand on main with a new tag. The gate and the builds run for main's tip, and the last job makes the tag at that commit together with the release, once everything has passed. A run that fails therefore leaves no tag behind, where a tag pushed first stays without a release.

The owner chose this when the first pre-release was due. Coy is developed in cloud sessions, which may push branches only, so a release that began with a pushed tag needed the owner's own terminal each time. A run that names an existing tag publishes it too. A pushed tag did as well until 2026-12-24: a release now proves which workflow on which branch made it (ADR 0028), and only a run on main can prove what an installed Coy asks for.

- **Nothing that changes `.github/workflows` is merged while a release runs.** The workflow's token has no workflow permission, and without it GitHub makes a new tag only on a commit whose workflow files also stand, unchanged, on a branch. The last job would fail, and the release would start again on the new tip.
- **The release builds use no dependency cache.** A run on main would have saved four, the core and the desktop for each system, but the caches of `ci.yml` already fill the repository's 10 GB (thirteen, 9.8 GiB together), so pull requests would have lost some of theirs. No release build had ever found a cache, because only runs on main save them and there had been none. The Windows core, the longest build, takes 56 minutes without one, against 43 for the gate that runs beside it.

## Amended: a merge publishes by itself (2026-12-22)

The owner decided that Coy releases by itself, pre-releases now and stable releases later, as EqualizerAPO-XT and the owner's other repositories do. A merge to main is the release: nobody is asked before a version is published, and nobody starts a run. This replaces decision 4's "pre-releases only" and "the owner's decision" for each publication, and the 2026-12-21 amendment's run by hand, which stays as a way to publish a version by name.

- **Whether.** A push to main publishes when something that goes into an archive has changed since the last published release (`SHIPS_NOTHING` in `scripts/ci/release-plan.mjs` lists the paths that do not). Documentation, tests, CI and tools wait for the next one. The paths decide, not the titles: an upstream merge brings hundreds of commit subjects that say nothing about Coy, and a wrong title cannot keep a fix from being released. The comparison starts from the last published release, so the changes of a run that failed go out with the next one.
- **Which version.** `.github/release.json` holds the stage and the lowest version the next release may take. In the stage `pre` the number of `vX.Y.Z-pre.N` goes up by one. In the stage `stable` the last pre-release becomes `vX.Y.Z`, and nothing else has to change for that. Once a stable version is out, the strongest change since the last one raises it, in both stages: `feat:` the minor version, `!` or a `BREAKING CHANGE:` footer the major one (the minor one before 1.0.0), anything else the patch. A version never goes back, neither below one that is published nor below the one a pre-release announced, and a number whose tag exists without a release is passed over. The titles of the merged pull requests say which, as in the owner's other repositories; only changes that ship count. Going stable, or to 1.0.0, is a change to that file and stays the owner's decision.
- **No commit to main and no deploy key.** The other repositories push a version commit past main's rules with a deploy key. Coy stamps the version in the build checkout, so the tags are the only record of it and the workflow needs no secret.
- **One gate per commit.** The builds start with the push, beside main's own run of `ci.yml`, and the release waits for that run instead of repeating it: about an hour from the merge. A commit that is not main's tip still gets a gate of its own.
- **Releases queue, and give way.** One release of main runs at a time, and a newer push takes the place of one that waits. Runs by hand stand outside that line, where they would take the place of a push. A release ends without publishing, and without failing, when a newer push cancelled its commit's gate, or when a later merge changed `.github/workflows` while it ran: GitHub would refuse its tag, and the later merge's own release carries its changes. Merges therefore no longer wait for a release. A release whose gate has passed is published even when main has moved on, since that commit is tested and the next version follows it.
- **The last look is right before the release.** The publish job reads the published versions again, so a second run, or an old one started again after a newer version came out, fails instead of publishing a lower version. It never publishes from a pull request's run, whose plan is the pull request's own code.
- **What a person checked by hand is a check now.** Nobody looks at a version before it is out, so the last of the acceptance runs of the first pre-release joined the build job: `scripts/check-archive-egress.mjs` runs the unpacked core in a network of its own and fails when it looks up a host that README.md's "Network use" does not name.

## Amended: versions that rise, below 1.0.0 (2026-12-25)

The owner asked on 2026-12-24 for an end to the growing row of `0.1.0-pre.N`, "at the moment you see that the product does its job": versions that rise, still marked as pre-releases. The judgement was left to whoever maintains Coy, and was held to two things. A real agent on a real account has done real work on Windows, from the sign-in to the changed files: the owner has worked with it since the setup exists. And nothing is known that loses a conversation or work.

- **A stage between the two.** `preview` takes `v0.Y.Z`: the first is `v0.1.0`, a `feat:` raises Y, anything else Z, and so does a breaking change raise Y. The other two stages stay as they are, but `stable` starts at 1.0.0, so a number below it never says more than it means.
- **Below 1.0.0 a release is a pre-release on GitHub, whatever its name.** An installed Coy goes by the same rule: whoever has a version below 1.0.0 is offered every newer one, also those that GitHub marks. Without that, nobody would come from 0.1.0 to 0.2.0, for the updater asked for stable versions alone as soon as a number had no `-pre`. Versions up to 0.1.0-pre.28 take 0.1.0 by the rule that they have.
- **What stays the owner's decision** is 1.0.0, and with it the promise to change nothing without a warning.

## Amended: a merge of documents starts nothing on main (2026-12-31)

A pull request that changes documents alone has long run the jobs `changes` and `complete` and no other. Its merge then ran every job on main for about an hour, for texts that no job reads, and took the place of whatever ran there. The owner asked that such a pull request passes by the long gate and the release.

- **The trigger decides, not a job.** `ci.yml` and `release.yml` have the same `paths-ignore` for a push: `docs/` and the Markdown at the root, by name. A push that changes nothing else starts neither. A job that decided it later would be too late: a run that has started has already cancelled the gate of the merge before it and has taken the place in the release's line, and it would need proof that the commit before it passed. What does not start leaves both alone.
- **What ships is not among them.** `NOTICE.md` goes into every archive, and the Markdown under `src/` is what the models are told. The list has only names and whole folders. `scripts/ci/ci-wiring.slow.test.mjs` holds both workflows to one list, and each file in it to this: it selects no job of a pull request, it goes into no archive, and a test that reads it runs in `changes`.
- **The pull request checks the documents.** `scripts/check-documents.mjs` finds links that lead to nothing, and a Korean page whose headings no longer go with the English one. The examples of `docs/hooks.md` are run there too. All of it takes seconds, and every pull request does it, since moving a source file can break a link as well.
- **Main's tip may have no run.** A release that is started by hand with a new tag therefore gets a gate of its own, as one with an existing tag did. And the release of a merge asks for the newest run of the gate, not for main's tip, to learn whether a newer push has cancelled its own.
- **Documents may be merged while main's gate or a release runs.** They stop neither. A release that has failed is not made up for by a merge of documents: the next merge of anything else publishes what it would have.
