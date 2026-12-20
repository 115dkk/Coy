# Testing

Repository mechanics for contributors and CI. Judgement on what and how to
test lives in the built-in `test-suite` skill, not here.

## Discovery and lanes

`npm test` (root and `apps/desktop`) runs `scripts/test.mjs`, which globs every
`*.test.mjs` and `*-test.mjs` under `src/` and `scripts/` of the invoking
package. A file joins the suite by existing; `package.json` lists no test
paths. The root package also discovers `packages/**` (the workspace packages,
`*.test.ts` included, run through tsx) and `apps/mixdogd-npm`, so those tests
run in the root fast and slow lanes. The lane comes from the file name:

| Name                  | Lane     | Runs                                                                                                             |
| --------------------- | -------- | ---------------------------------------------------------------------------------------------------------------- |
| `*.test.mjs`          | fast     | `npm test`; every pull request and push in `ci.yml` (job `runtime`)                                              |
| `*.slow.test.mjs`     | slow     | `npm run test:slow`; its own gate job beside the fast one                                                        |
| `*.live.test.mjs`     | live     | `npm run test:live --prefix apps/desktop` (the root has no live test); needs a built artifact or live system     |
| `*.electron.test.mjs` | electron | `npm run test:electron` (apps/desktop); needs a real Electron and window-capture surface, never two runs at once |

A file over ~10s alone is renamed `*.slow.test.mjs`; nothing else changes. The
desktop fast lane is split three ways and the slow lane six ways, one machine
per shard. `scripts/test.mjs` assigns files using `scripts/ci/desktop-shard-weights.json`
before calling `node --test`. The root default lane is sharded by
`scripts/ci/node-shards.mjs`, which sizes the count from the files
the lane discovers (one shard per 250 files, at most three; one today).

## Runner flags

- `npm test -- src/runtime/office` narrows to a path substring; `--test-*`
  flags forward to `node --test`. Every run ends with the slowest files.
- `npm test -- --changed [filter...]` runs only discovered files whose relative
  references (`import … from`, `export … from`, `import()`, `require()`,
  `new URL(…, import.meta.url)`) reach a repository change against `HEAD`,
  including deletions and untracked files. To state the change set explicitly
  instead of diffing the whole working tree, pass `--changed-since <ref>` (a
  commit range like `A..B` omits untracked files), `--changed-paths
  <path[,path...]|@file>` (repeatable), or `--changed-paths-file <file>` (one
  path per line or NUL-separated; `-` reads stdin); explicit paths may be
  cwd-relative, repo-relative, or absolute. For computed inputs, put
  `// @test-input ./relative/path` in the reader; a trailing slash declares a
  directory's contents. References can cross package boundaries, and a changed
  `--import` preload (or any file it transitively reaches) selects every test
  of the lane, while test discovery and lanes stay local. Every changed path
  not accounted for by the selection is listed on stderr with why (`outside
  this package`, `no test reaches it`, `only reached in <lane> lane`, etc.);
  the exit code reflects only test results (0 when no tests run). Use a test
  path filter **without** `--changed` for an undeclared input. The full lanes
  still gate the push.
- `node scripts/test-direct.mjs [Node test options] <files...>` takes exact
  paths or globs with no discovery or lane filtering, the same summary and
  full-log reporting, and forwards Node options unchanged (heap limits,
  preloads). A named file or glob that matches nothing fails the run (Node
  itself exits 0 on it). An explicit `--test-concurrency` wins over the environment
  budget. Example:
  `node scripts/test-direct.mjs --test-name-pattern=parsing src/example.test.mjs`.
- The console summary omits passing test names; failures, warnings, skip/todo
  reasons, totals and slow-file timings remain. `Full test log:` points to an
  unfiltered report in a unique temporary directory.
- The runner supplies a temporary `MIXDOG_TEST_OOXML_CACHE_DIR` for the pinned
  Office schema validator; downloads are lazy and serialized across processes.
- The desktop tests that bundle the renderer call `build` from
  `apps/desktop/src/renderer/test-support/cached-build.mjs`, not esbuild's: one
  entry per build's options in `MIXDOG_TEST_BUNDLE_CACHE_DIR` (the runner gives
  each run a temporary one; without it every call is a plain esbuild build),
  served only while every file the metafile lists,
  every plugin-loaded module and the package/tsconfig files beside them are
  byte-identical; processes asking for one entry at once build it once.

## Local runs

There is no local copy of the gate any more: `npm test`, `npm run test:slow` and the Rust commands in "Running them" below
are the lanes CI runs, one by one.

## The Rust core's committed suite

The tests in git say what the product does, with the expectation written in the test (or derived from a stated rule). Comparisons
of the Rust core with the retired Node implementation (their recorders, the data they recorded and the tests built on it) are
not part of the repository, tracked or local: a working tree holds what git holds, and a clean checkout builds every crate and
test target and passes the `ci` nextest lane. Cargo builds every `tests/*.rs` (and `src/bin/*.rs`) file it finds in a crate, so
an untracked test file in a working tree would be built as a test target; `check-clean-checkout.mjs --build` refuses one in CI.

**Conventions for the committed tests.**

- A feature's tests live in the module of the code they test (`mod tests` of the file, or a `<feature>_tests.rs` beside it), and
  in `tests/<feature>.rs` for the crate's public surface; a test names the behaviour (`a_stopped_session_refuses_new_turns`), not
  an origin.
- Expectations are written in the test, or derived from a stated rule in a comment; they are not copied from a recording.
  Inputs are small and committed beside the test.
- Committed test code, comments and names do not refer to Node, recorders, recordings or parity.
- No tracked file declares, includes or reads an untracked file; a test that needs recorded data is not added to the tree.
- A test that needs a machine path, a prebuilt binary, a second volume or a user's data is `#[ignore]`d with its reason and run by
  the nextest profile that names it (`native/core/.config/nextest.toml`), never by `ci`.

## The Rust core's test set

The core (`native/core`) has one set of tests: every test in git (the committed suite). Each says what the product does with the
expectation written in the test. A clean checkout builds and runs all of it, and this is what CI runs.

### Running them

The tests run with `cargo nextest` from `native/core` (`cargo install cargo-nextest`; CI uses 0.9.151, the version
`.config/nextest.toml` is written for). A machine may have a wrapper that sets the build environment; the commands below are what
it runs.

```sh
cd native/core
cargo nextest run --workspace --profile ci            # the tracked feature tests, as CI runs them (no retries)
cargo nextest run -p <crate>                           # one crate, `default` profile
cargo nextest run --profile agent --workspace         # the build gate's profile; runs what `default` runs
```

For a single package with `test-features` in `[package.metadata.mixdog]`, add the listed features to the command
(for example, `-p mixdog-ai --features count-work,replay-bytes,test-support,virtual-clock`). The local Cargo gate and
the lane runner supply them automatically. A workspace build gets them from the other packages.

The commands above run exactly the tracked suite in any working tree that holds no untracked test file (see above).

The tests need no network. The tracked tests that run `node` need it on the search path, and `mixdog-office`'s
`tests/pptx_script.rs` also reads `node_modules/pptxgenjs` and `jszip` of the repository root: it returns early (a pass)
without them, so run `npm ci` at the root before a run you want to count.

### Nextest profiles

The list at the top of `native/core/.config/nextest.toml` is the one place that says where every test runs. In short:

| Profile                                                                   | Tests                                                                                | Where                    |
| ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ | ------------------------ |
| `default`                                                                 | every test that is not `#[ignore]`d                                                  | locally; the merge check |
| `ci`                                                                      | `default` with no retries and a log that names slow and failing tests                | CI `core-tests-*`        |
| `agent`                                                                   | the build gate's profile; runs what `default` runs                                   | locally                  |
| `pg`                                                                      | `#[ignore]`d composed-core tests of `mixdog-app-server-daemon` (needs Postgres)      | CI `core-pg*`, locally   |
| `services-pg`                                                             | `#[ignore]`d memory tests of `mixdog-services` (needs Postgres)                      | CI `core-pg*`, locally   |
| `services-models`, `migration-corpus`, `office-throughput`, `pwsh-50-mib` | `#[ignore]`d tests that need models, a user's data, LibreOffice or a 414 MiB command | by hand only             |

### The Postgres profiles

`pg` and `services-pg` run `#[ignore]`d tests, so they take `--run-ignored only`; they need an unpacked PostgreSQL
runtime named by `MIXDOG_PG_RUNTIME` (with it unset or broken they fail, they do not skip). The runtime is the asset the
repository manifest `src/runtime/memory/data/runtime-manifest.json` names for the platform (the one the product downloads).

```sh
node scripts/ci/provision-pg-runtime.mjs <folder>                 # downloads, hash-checks and unpacks it; prints MIXDOG_PG_RUNTIME=<folder>
export MIXDOG_PG_RUNTIME=<folder>
cd native/core
cargo nextest run --profile services-pg --run-ignored only -p mixdog-services
cargo nextest run --profile pg --run-ignored only -p mixdog-app-server-daemon
```

The postmaster refuses to run as root or as an elevated user. Tests of both profiles share the `pg-cluster` group, so the tests
that start a cluster of their own run one at a time. The daemon's composed tests run their core in a child process under a budget
of 690 s and are given 720 s by an override in the config.

## CI

Coy's CI is two workflows on GitHub-hosted runners, Linux and Windows only (docs/adr/0014-ci-and-pre-releases.md).

### The gate, `ci.yml`

| Run                                              | Rust core                                                                                | Other lanes     |
| ------------------------------------------------ | ---------------------------------------------------------------------------------------- | --------------- |
| Pull request                                     | the crates the change can affect: built and tested on Linux, linted on Linux and Windows | by changed path |
| Full gate: a push to main, a call, `full` manual | every crate: tested on Linux and Windows, linted on Linux and Windows                    | every lane      |

`complete` is the one check a merge needs. A full run requires every job to have succeeded (a skipped job is a missing leg); a
pull request may skip a job its change did not select and must pass every job it did. Each job's selection is repeated in
`complete`, and `scripts/ci/ci-wiring.slow.test.mjs` compares the two, so a job added without its line fails that test.

- **Selection.** `changes` diffs the pull request against its base (both sides of a rename) and sets one flag per lane.
  `scripts/ci/core-select.mjs` turns the changed paths into the Rust selection: the crates a change touches and every crate
  that depends on them, or the whole workspace for a core input outside the crates (`scripts/ci/core-inputs.mjs`
  `CORE_INPUTS`: the workspace manifest and lockfile, the toolchain pin, `ci.yml`, its actions and scripts, and every path
  outside `native/` a core build script or test reads). A partial selection is resolved once against the whole build
  (`scripts/ci/core-align.mjs`), so a crate compiles with the features the whole workspace gives it.
- **Format.** `rustfmt` runs inside `changes`, before any job fans out.
- **Rust core.** `core-build-linux` compiles the selection's tests once (`cargo nextest archive`, the workspace crates through
  the parallel front end of `scripts/ci/rustc-threads.rs`) and `core-tests-linux` runs the archive in legs
  (`--partition slice:k/N`, one leg per 3,000 tests, at most six). `core-pg` runs the Postgres profiles from the same
  archive, `core-doctests` the rustdoc examples, and `core-entry` the entry scenarios against the development `mixdogd`
  that `mixdogd-linux` builds. `core-lint` compiles the same selection on plain stable with clippy, on Linux and Windows.
  `core-tests-windows` (full gate only) builds and tests on Windows in one job.
- **Node.** `runtime` (the root default lane, sharded by `scripts/ci/node-shards.mjs`), `runtime-slow` and `packages`.
- **Native tools.** `spawn`, `patch`, `graph`, `secure-desktop` and `computer-backend`, each when its files change.
- **Caches.** Only a full build on main writes the compiled-dependency caches (`core-deps-*`, `mixdogd-deps-*`); pull requests
  read them. The development `mixdogd` is kept in a store keyed by its inputs (`core-select.mjs` `store_key_mixdogd_dev`).
  `cache-prune.yml` deletes superseded entries on main.

### Pre-releases, `release.yml`

Every release is a GitHub pre-release and none is marked latest. Pushing a tag `vX.Y.Z-pre.N` runs the full gate for the
tagged commit, builds the core's programs for Linux x64 and Windows x64 in the release profile (the version is stamped by
`scripts/set-core-version.mjs` in the build checkout only), checks that `mixdogd --version` names it, packs one archive per
platform (`scripts/npm-runtime-assets.mjs --from`), writes `SHA256SUMS` and publishes. A manual run with `tag` does the same for
an existing tag; without it, and on a pull request that touches the workflow or what it runs, it builds and packs only.

### What each layer guarantees

The aim: nothing in the tracked suite may depend on a file git does not hold. Three layers: two guarantee something, the
third only points.

1. **The clean checkout runs everything (guarantee).** The gate builds and runs every suite on a clean checkout. A test that reads an absent file and does not handle it fails there. This is the only layer that sees a
   path assembled at run time.
2. **Every invocation proves it ran, and skips are reviewed (guarantee, for what a runner reports as skipped or ignored).** A test
   that skips instead of failing passes without testing, and a command that never ran, ran nothing or is a leftover passes
   without testing anything. So every test invocation of the gate leaves a **receipt** (`scripts/ci/receipt.mjs`) and the job
   ends by naming its receipts to `scripts/ci/check-skips.mjs receipts <file>...`:
   - the runner creates the file _before_ it runs, with a fresh id and `complete: false`, and refuses to start when the file
     exists (one receipt per invocation, never reused); the reporter appends what each test was (ran, skipped, todo, with its
     message) and the runner closes it with the totals and the exit status. The check fails a receipt that is missing,
     unreadable, incomplete, from a run that failed, with **zero tests**, from another system, or whose id another receipt
     carries. Several commands in one step (the Windows Computer Use suites) have one receipt each.
   - Node lanes: `scripts/test.mjs` (`npm test`, `test:slow`, `test:electron`, the desktop and relay lanes), the direct runs
     through `scripts/ci/node-runner.mjs` (`packages/protocol-client`) and `apps/mobile/scripts/run-tests.mjs`
     (`npm test` and `test:e2e`), selected by `MIXDOG_RECEIPT=<file>`.
   - A runner a test starts for a suite whose result counts (today `web-push-electron-runtime.slow.test.mjs`, which runs
     `web-push.test.mjs` under Electron through `node-runner.mjs`) finds `MIXDOG_CHILD_RECEIPTS` and leaves a receipt in
     `<receipt>.children/`, which the check reads with its parent. Runners that tests start over throw-away fixtures
     (`scripts/test-runner*.slow.test.mjs`, `node-runner.test.mjs`, `check-skips.test.mjs`) are deliberately
     synthetic: `scripts/test.mjs` drops the receipt variable from the tests' environment and only `node-runner.mjs` and the mobile
     runner look for the children folder, so a fixture's skips never reach a lane.
   - Standalone Rust (`native/mixdog-{computer,spawn,patch,graph,secure-desktop}`, the process-tree helper) runs through
     `scripts/ci/run-nextest.mjs`, whose receipt records nextest's own JUnit testcases and listing; the workspace partitions and
     profile legs do the same, and `run-doctest.mjs` records the doctests. The Python `unittest` suites (mobile scripts, the
     benchmark harness) run through `scripts/ci/run-receipt.mjs` and `py-runner.py`. `check-skips.mjs --strict` accepts no skip at
     all.

   A skipped or todo Node test, an ignored Rust test and a skipped Python test fails the job unless an exact tuple in
   `scripts/ci/coverage/exceptions.json` names it (see "Deliberate exceptions" below).

   What this does not see: a test that **returns early without reporting a skip** (`if (!existsSync(p)) return;`) counts as a
   pass and no layer here can see it; the advisory scan `scripts/ci/scan-silent-returns.mjs` points at those shapes. Lanes the gate
   does not run (the live lane except `packaging-artifact.live.test.mjs`, the `*:integration` harnesses,
   `*.electron.test.mjs` off the Windows Computer Use leg) have no receipt. The Node `platforms` of an entry are only checked by the
   gate's own runs on those systems.
3. **A static scan points at likely readers early (advice, not a proof; it never fails the job).**
   `check-clean-checkout.mjs --readers` in `changes` (`continue-on-error`, hits are warning annotations, like the silent-return
   scan) tokenizes the tracked JS and TS files and names one that imports, requires, spawns or names a file a clean checkout of
   the change does not have (a tracked file `.gitignore` also covers, of any extension), or a file that does, followed until
   nothing new is found. Imports are resolved as Node does; comments are removed without
   dropping the code beside them. It reads source text: a path joined from pieces, taken from a variable or the environment is
   invisible to it, a read it flags may be harmless, and a read guarded by `existsSync` that returns quietly passes it and passes
   layer 2. It is advice because layer 1 is the guarantee: the same tests run on a clean checkout and fail there, or skip and are
   reviewed. `check-clean-checkout.mjs --build` (`core-build-*`, `mixdogd`, `core-lint`) is a different check: it fails a Rust build that has
   an untracked Cargo test target, by looking at the files themselves.

- Built-artifact checks run after their build: `verify:packaging-artifact`
  (`packaging-artifact.live.test.mjs`) in the desktop build job. A local run
  needs the same handoff: before packaging, ensure the lane's unpacked output
  does not exist and record `Date.now()` as `MIXDOG_PACKAGED_BUILD_STARTED_AT`.
  Set `MIXDOG_PACKAGED_OUTPUT` to the exact Electron Builder output directory
  name under `apps/desktop/dist` (for example, `win-unpacked` on Windows x64).
  The smoke rejects a missing handoff or an output created before that build.
- `npm run typecheck:packages` type-checks `packages/protocol-client` and
  `packages/protocol` (it needs `npm ci --prefix packages/protocol-client`).
- `npm run test:bench-tools` runs the two terminal-bench harness suites for
  the Rust core (`benchmarks/terminal-bench-2.1/harness/anthropic_oauth_preflight_rust.test.mjs`
  and `prebake-rust.test.mjs`).
- The desktop live lane is `packaging-artifact.live.test.mjs` only in CI
  (`verify:packaging-artifact`); the cursor-theme and clipboard live tests are
  manual Windows checks, and the `*:integration` desktop harnesses
  (`browser-host`, `browser-profile-import`, `remote-webrtc-sender`,
  `computer-host`) are manual with no CI owner.
- `suite-health.yml` runs every `test:*`/`smoke:*` script weekly through the
  opt-out enumeration in `scripts/suite-health.mjs` (stale exclusions fail
  closed, new scripts join) and opens a tracked issue on failure.

## Deliberate exceptions

A test reads product source text only when the code has no surface a test can
run. Each such file carries a why-comment at its source read. A new one needs a
reason below, or a different test.

**Original four** (Electron main modules a renderer test cannot import, where
they pin ordering invariants):
`apps/desktop/src/shared/remote-payload-limit.test.mjs`,
`apps/desktop/src/renderer/side-surface-background-errors.test.mjs`,
`apps/desktop/src/main/packaging.test.mjs` and
`src/runtime/office/office-live-runtime.test.mjs`.

**GitHub workflow YAML** (runs only on GitHub runners):
`scripts/ci/ci-wiring.slow.test.mjs`.

**Native code a test cannot run** (PowerShell host, C#, Rust; needs a real
desktop or the native toolchain):
`apps/desktop/src/main/computer/host/host-source-pins.test.mjs`,
`apps/desktop/src/main/computer/host/action-coverage.test.mjs`,
`apps/desktop/src/main/computer/overlay/cursor-glide.test.mjs`,
`apps/desktop/src/main/computer/backend/shared-input-observation.slow.test.mjs`
(asserts the C# declarations it patches before compiling the source) and
`apps/desktop/src/shared/secure-desktop-grant.test.mjs`.

**Electron main, entry or build modules that cannot be imported** (`index.ts`,
`electron.vite.config.ts`, an injected script string):
`apps/desktop/src/main/remote-access-window.test.mjs`,
`apps/desktop/src/main/desktop-pet-window.test.mjs`,
`apps/desktop/src/main/ssh/remote-bootstrap.test.mjs`,
`apps/desktop/src/renderer/monaco-setup.test.mjs` (the Vite config lines),
`apps/desktop/src/main/packaging-artifact.live.test.mjs` (the built `daemon.cjs`
is checked for an `electron` import before it is loaded).

**Built documents stamped at build time:**
`apps/desktop/src/main/remote-webrtc/sender-session.test.mjs` (the sender HTML
source carries the CSP placeholder the build stamps).

**Renderer surfaces that need Monaco, xterm or bundler-only modules:**
`apps/desktop/src/renderer/editor-format-document.test.mjs`,
`apps/desktop/src/renderer/editor-top-row.test.mjs`,
`apps/desktop/src/renderer/monaco-setup.test.mjs` (the `?worker` switch),
`apps/desktop/src/renderer/terminal-local-echo.test.mjs` and
`apps/desktop/src/renderer/remote-screen-helper.test.mjs` (a private copy table
inside a pane that needs the whole remote-screen stack to mount).

**Document-to-source audits:**
`src/runtime/office/pptx-skill-kit.slow.test.mjs` (every hard rule in the skill
documents names a review code that appears in the runtime sources).

**TypeScript tables and private literals Node cannot import:**
`apps/desktop/src/renderer/transcript-tool-row-pairs.test.mjs` (guidance
sentences private to runtime tool modules).

**Office COM:** `src/runtime/office/office-runtime-com.test.mjs` (the
PowerShell COM host runs only against installed Microsoft Office).

**Cross-stylesheet invariants and rules jsdom cannot cascade** (the sheets are
parsed, not rendered):
`apps/desktop/src/renderer/appearance/theme-file.test.mjs`,
`apps/desktop/src/renderer/pane-cover-mark.test.mjs`,
`apps/desktop/src/renderer/pane-dock-chrome.test.mjs`,
`apps/desktop/src/renderer/side-panel-position.test.mjs`,
`apps/desktop/src/renderer/skin-transparency.slow.test.mjs`,
`apps/desktop/src/renderer/skin-companion.slow.test.mjs`,
`apps/desktop/src/renderer/mobile-surface.test.mjs` (the phone pill height is a
custom property that jsdom leaves as an unresolved `var()`),
`apps/desktop/src/renderer/connect-copy.test.mjs` (one rule text shared by
three surfaces), `apps/desktop/src/renderer/edge-swipe.test.mjs` (jsdom does
not expose `touch-action`, so the absence of a blanket rule is read from the
sheet) and `apps/desktop/src/renderer/mobile-chrome-layout.test.mjs` (the
address-field `min-width` sits inside `@media (max-width: 640px)`, which jsdom's
`getComputedStyle` does not evaluate).

## Published packages carry no tests

`package.json` `files` excludes `src/**/*.test.mjs`, `src/**/*.test.jsx` and
`scripts/*.test.mjs`; test sources are also excluded from the prepared-runtime
cache key in `desktop-runtime.yml`.
