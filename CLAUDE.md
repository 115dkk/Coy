# CLAUDE.md

Instructions for Claude Code sessions in this repository. Decisions are in `docs/adr/`, terms in `CONTEXT.md`, and test
and CI mechanics in `docs/testing.md`.

## Merging pull requests

- When a pull request's CI passes, merge it at once, without asking. The owner set this standing rule on 2026-12-20.
- "CI passes" means every check on the pull request's current head has finished as success or skipped. That covers
  `complete` (the aggregate of `ci.yml`) and, when the change starts them, `dependency-audit` and the `Release`
  rehearsal. The pull request must also have no merge conflict. A failed, cancelled or pending check means not yet.
- Merge with a merge commit (`merge_method=merge`, "Create a merge commit"). Never squash or rebase.
  - An upstream merge keeps upstream's history as a parent only through a merge commit.
  - The commits CI tested stay on `main` with their hashes.
  - A pull request stacked on another one's branch keeps working.

  `git log --first-parent main` shows the history one pull request at a time.
- A pull request stacked on another one's branch is retargeted to `main` once the lower one has merged. It merges after
  its own CI passes.
- After a merge, watch the `main` runs it starts, `CI` and `Release`, until they end, as for any push.
- A pull request that changes documents alone (`docs/` and the Markdown at the root but `NOTICE.md`) runs `changes` and `complete`,
  and its merge starts nothing on `main` (ADR 0014). It may therefore merge while `main`'s runs for another merge go on. Give a
  text a pull request of its own when nothing else has to change with it.

## Releases

- A merge to `main` publishes by itself, previews below 1.0.0 now and stable releases later (ADR 0014). The owner decided this on
  2026-12-22, for both kinds, as in the owner's other repositories. Do not ask before a version is published, and do not
  start a release by hand.
- A release goes out when something that ships has changed since the last one. `scripts/ci/release-plan.mjs` decides that
  from the paths, and the version from `.github/release.json`: its `stage` says which kind of version comes next, and its
  `version` is the lowest it may take. To make the releases stable is the owner's decision.
- Title every pull request `feat: …`, `fix: …` or another type, with `!` for a breaking change. The titles are the release
  notes, and they decide how far the version goes up. Write them for a person who uses Coy. A title with
  `[skip ci]` in it would keep both `CI` and the release from starting on `main`.
- The work ends when the release is out: after a merge that ships something, check that the version is on the Releases page with
  its eleven files.
- A release that fails leaves no tag, and the next merge that starts one publishes what it would have. Rerun its failed jobs
  once for a known flake, and only on the newest release run; for anything else, fix it on `main`. When `CI` failed on `main`,
  rerun that first, then the release's `main_gate`.
- To publish a version by name, run `release.yml` with it:

  `gh api -X POST repos/115dkk/Coy/actions/workflows/release.yml/dispatches -f ref=main -f 'inputs[tag]=vX.Y.Z'`

## What an update may change

A newer Coy opens the home of every version from 0.1.0 on, and the version before it opens it again (ADR 0032).
`node scripts/check-update-keeps.mjs --released --new <folder with coyd>` tries it, in the CI of a core change and in every release.
A finding is a loss for somebody who updates: repair it, also when it came with upstream. Only a change that is meant goes into
`scripts/update-changes.json`, and its pull request has a `!` in the title.

On the phone and the desktop, repair a loss on opening an old record. When today's writes need a record, use the new store in the
script and include its answer in `says`. Run the command for the side that changed, replacing `0.14.0` with the last
published version, not the one being made:

- In `native/phone/android`: `./gradlew :app:testDebugUnitTest --tests '*KeptTest' -PkeptAfter=0.14.0`
- In `native/phone`: `COY_KEPT_AFTER=0.14.0 cargo test -p coy-phone-core --locked --test kept`
- In `native/desktop`: `COY_KEPT_AFTER=0.14.0 cargo test -p coy-desktop --locked --lib kept`

Review `kept/after-<version>` and include it with the change. A second recording between releases replaces the first.
Leave earlier folders alone and run the tests again without the recording option. `@files@` in a picture's address
stands for the app's private files folder on the phone that opens it.

## Before pushing a change to the Rust core

The checks that pull-request CI runs on a core change and that a narrower local run tends to miss:

- `npm test` at the repository root. Only coyd's and coy's crates inherit the workspace version, so that a new version
  leaves the others compiled; every other crate pins one of its own, `0.0.0` as a rule. No test checks that.
- `python3 scripts/rust-core/unify-test-features.py native/core` reports no manifest to change (core-lint). A new crate
  gets its block with `--write`.
- `native/desktop` and `native/mixdog-spawn` build core crates by path, `mixdog-workspace-hack` among them. After a change
  to their manifests or to the hack crate, update those lockfiles (`cargo metadata --offline` in each) and check that
  `cargo metadata --locked` passes there.
- `node scripts/rust-crates-notice.mjs --check` and `--set desktop --check`.
- Tests that fail only as root (file permissions) pass as an unprivileged user; rerun such a test binary with
  `setpriv --reuid=65534 --regid=65534 --clear-groups` from a directory that user can read before calling it a failure.

## Merging upstream Mixdog

- Bring upstream (`tribgames/mixdog`) in with `git merge`, never by cherry-picking or squashing. The next merge then
  starts from the last upstream commit merged.
- What Coy removed stays removed: the Electron desktop, the phone, the relay and upstream's workflows. Coy's ADRs win
  where an upstream change disagrees with them.
- Start it with `git -c merge.directoryRenames=false merge --no-commit upstream/main`. Otherwise git moves upstream's new
  renderer files into `native/desktop/assets/i18n`. Then `git rm` what comes back under `apps/`,
  `native/core/crates/mixdog-relay` and `.github/workflows`, and list what the merge adds
  (`git diff --cached --name-status --diff-filter=A`): a new file arrives without a conflict.
- Generate the generated files again instead of resolving them: the lockfiles (`cargo metadata --offline`), the workspace
  hack (`cargo hakari generate`), the crate notices (`node scripts/rust-crates-notice.mjs`, each `--set`) and, when
  `native/desktop/assets/theme` changed, the theme's records (`node crates/coy-theme/tools/golden.mjs` in `native/desktop`).
- Compile the whole program (`cargo check -p mixdog-cli` in `native/core`). Coy's own crates call upstream's functions, and
  a renamed one breaks them without a conflict.
- Run the tests of `native/desktop` too (`cargo test --locked --workspace`): its catalogs and its theme come from upstream.
- Run `node scripts/brand/apply.mjs --write`, then `cargo fmt --all` in `native/core`: Coy's name is shorter. A merged test
  that still looks for upstream's name can pass without testing anything.
- Run `node scripts/check-documents.mjs`: a file that upstream has moved or removed leaves links in `docs/` that lead to nothing.
- Upstream fixes its own workflows too. Read those changes for a cause Coy's `ci.yml` shares, and port them by hand.
