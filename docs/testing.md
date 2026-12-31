# Testing

Repository mechanics for contributors and CI. Judgement on what and how to
test lives in the built-in `test-suite` skill, and on clearing out tests in
`code-tidy`, not here.

## Discovery and lanes

`npm test` runs `scripts/test.mjs`. It finds `*.test.mjs` and `*-test.mjs` at the repository root (shallow) and
under `src/`, `scripts/` and `packages/` (recursive). Under `packages/` it also finds `*.test.ts` and loads them with tsx.
It skips `scripts/rust-core/` and leaves `packages/protocol-client/test/` to an explicit
`npm test -- packages/protocol-client/test/` in the `packages` job. Benchmark tools run separately, outside the gate.
The lane comes from the file name:

| Name              | Lane | Runs                                                                                         |
| ----------------- | ---- | -------------------------------------------------------------------------------------------- |
| `*.test.mjs`      | fast | `npm test`; the `runtime` job when selected                                                  |
| `*.slow.test.mjs` | slow | `npm run test:slow`; its own gate job beside the fast one                                    |
| `*.live.test.mjs` | live | `node scripts/test.mjs --lane live`; needs a built artifact or a live system (no file today) |

A file over ~10s alone is renamed `*.slow.test.mjs`; nothing else changes. The
default lane is sharded by `scripts/ci/node-shards.mjs`, which sizes the count
from the files the lane discovers (one shard per 250 files, at most three; one
today).

## Writing fast tests

Each rule below was a slow or intermittent test in this repository. The general method is the built-in
`test-suite` skill.

- Wait on what the code produces: its promise or message, the server's close, a reply read to its framing.
  Never end a read on a silence window, a fixed frame count or a sleep. When time is the subject, use a
  fake or paused clock (`t.mock.timers`, `tokio::time::pause`) or the code's own timestamps.
- Dial the address the test server bound (`127.0.0.1` and the port it reported), never `localhost`:
  Windows tries `::1` first and spends the test's budget there.
- Start a browser, server or process once per file. Give each test a fresh context, page or data
  directory instead of a fresh launch.
- In the Rust core, a test of public behaviour goes in the crate's replay `it` target
  (`mixdog-core-session-replays`, `mixdog-core-replays`), not in a `#[cfg(test)]` module of a large
  crate. A test-only edit then rebuilds the small target in seconds, not the crate's unit tests.
  A test that needs private fixtures stays inline.
- Independent slow stages, such as the PostgreSQL profiles, run beside the main test run, not after it.
- Restore what a test changes in the process (environment, working directory, timers, mocks) in its
  teardown. A test that starts a process ends the whole tree before it finishes.
- A file over ~10s alone goes to the slow lane. A file that is slow only in a full run is contention:
  find its cause, do not move it.

## Runner flags

- One case instead of a whole file, while editing: name the file and part of the case's title (a regular expression):
  `npm run test:slow --silent -- scripts/test-runner.slow.test.mjs --test-name-pattern="CLI executes a failing test"`.
  A pattern that matches no case fails the run. Run the file once at the end.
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

### The phone

`native/phone` is a workspace of its own (`cargo test --workspace` there): the phone's core against a scripted core, and its face for
Kotlin. The software phone, `coy-soft-phone`, is the same core in a console, and a script drives it against a real `coyd` with a
scripted model. It starts a task, cuts the connection in the middle of the turn and again while a request is on the screen, answers
the request, stops a turn, and compares what the phone showed with what a second one reads afterwards. It takes seconds.

```sh
(cd native/phone && cargo build -p coy-soft-phone)
cargo build --release --manifest-path scripts/rust-core/tree-helper/Cargo.toml
node scripts/rust-core/soft-phone.mjs --coyd <coyd> --phone native/phone/target/debug/coy-soft-phone
```

### Nextest profiles

The list at the top of `native/core/.config/nextest.toml` is the one place that says where every test runs. In short:

| Profile                                              | Tests                                                                           | Where                    |
| ---------------------------------------------------- | ------------------------------------------------------------------------------- | ------------------------ |
| `default`                                            | every test that is not `#[ignore]`d                                             | locally; the merge check |
| `ci`                                                 | `default` with no retries and a log that names slow and failing tests           | CI `core-tests-*`        |
| `agent`                                              | the build gate's profile; runs what `default` runs                              | locally                  |
| `pg`                                                 | `#[ignore]`d composed-core tests of `mixdog-app-server-daemon` (needs Postgres) | CI `core-pg*`, locally   |
| `services-pg`                                        | `#[ignore]`d memory tests of `mixdog-services` (needs Postgres)                 | CI `core-pg*`, locally   |
| `services-models`, `migration-corpus`, `pwsh-50-mib` | `#[ignore]`d tests that need models, a user's data or a 414 MiB command         | by hand only             |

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

| Run                                              | Rust core                                                                                  | Other lanes     |
| ------------------------------------------------ | ------------------------------------------------------------------------------------------ | --------------- |
| Pull request                                     | the crates the change can affect: tested on Linux and Windows, linted on Linux and Windows | by changed path |
| Full gate: a push to main, a call, `full` manual | every crate: tested on Linux and Windows, linted on Linux and Windows                      | every lane      |

A push to main that changes documents alone (`docs/` and the Markdown at the root but `NOTICE.md`; `paths-ignore` in both workflows)
starts neither workflow. Its pull request runs `changes`, which checks the documents of every pull request
(`scripts/check-documents.mjs`), and `complete`.

`complete` is the one check a merge needs. A full run requires every job to have succeeded (a skipped job is a missing leg); a
pull request may skip a job its change did not select and must pass every job it did. Each job's selection is repeated in
`complete`, and `scripts/ci/ci-wiring.slow.test.mjs` compares the two, so a job added without its line fails that test.

- **Selection.** `changes` diffs the pull request against its base (both sides of a rename) and sets one flag per lane.
  `scripts/ci/core-select.mjs` turns the changed paths into the Rust selection: the crates a change touches and every crate
  that depends on them, or the whole workspace for a core input outside the crates (`scripts/ci/core-inputs.mjs`
  `CORE_INPUTS`: the workspace manifest and lockfile, the toolchain pin, `ci.yml`, its actions and scripts, and every path
  outside `native/` a core build script or test reads). A partial selection is resolved once against the whole build
  (`scripts/ci/core-align.mjs`), so a crate compiles with the features the whole workspace gives it. A file that only its
  own crate's tests compile selects that crate and the crates that read the file, not the crates above it: a file of a
  `tests/`, `benches/` or `examples/` target, or a module whose declaration stands under a plain `#[cfg(test)]`. Anything
  the script cannot prove (a declaration behind another `cfg`, one made through `#[path]`, a file the product includes)
  counts as product. An input outside the crates that `INPUT_READERS` (`core-inputs.mjs`) names, such as `src/`, the protocol
  packages or `package.json`, selects the crates listed for it, with their dependents where a build reads it. A test that
  starts a program of another package is in `TEST_PROGRAMS` with that package, which a selection of the test's crate then
  builds too. `scripts/ci/input-readers.mjs` fails the wiring test when a crate reads such an input, or a test looks for such
  a program, and is not listed.
- **Format.** `rustfmt` runs inside `changes`, before any job fans out.
- **Rust core.** `core-build-linux` compiles the selection's tests once (`cargo nextest archive`, the workspace crates through
  the parallel front end of `scripts/ci/rustc-threads.rs`) and `core-tests-linux` runs the archive in legs
  (`--partition slice:k/N`, one leg per 3,000 tests, at most six). `core-pg` runs the Postgres profiles from the same
  archive, `core-doctests` the rustdoc examples, and `core-entry` the entry scenarios against the development `coyd`
  that `mixdogd-linux` builds only for a selection containing `mixdog-entry`. `core-lint` compiles the same selection on plain stable with clippy, on Linux and Windows.
  `core-tests-windows` builds and tests the same selection on Windows in one job; the hand-off scenarios run there only for a
  build of every crate, and `core-entry` runs them on Linux for a pull request.
- **Node.** `runtime` and `runtime-slow` run independently of the development daemon. On pull requests they follow
  `src/`, `scripts/`, `packages/`, `.github/`, the root npm manifests and the native files their tests read. These include
  the Rust sources scanned by the CI wiring tests, Cargo manifests and locks, nextest settings, the parity sample and
  Office page scripts. `runtime` runs the page tests explicitly on its first shard. `packages` type-checks both packages
  and runs the client suite only for changes under `packages/`, to `scripts/test-tsx.mjs` or to the root npm manifests.
  The full gate runs all three jobs.
- **Native tools.** `spawn`, `patch`, `graph`, `secure-desktop` and `computer-backend`, each when its files change.
- **Desktop.** `desktop` checks `native/desktop` (the GPUI workspace, ADR 0015) on Linux and Windows: format, clippy with
  warnings denied, and the tests, with the workspace's own toolchain pin (GPUI needs Rust 1.100 or later). The Linux leg also
  checks `LICENSES/rust-crates-desktop-NOTICE.txt` against the lockfile (`scripts/rust-crates-notice.mjs --set desktop
  --check`).
- **Browser engine.** `engine-host` checks all of `native/coy-engine` that is not Servo (ADR 0009) on Linux and Windows, and the
  notice of its crates. It downloads Gecko from Mozilla and runs `coy-gecko` with it (ADR 0040): the tests of its scripts and the self
  test. Servo itself is built, tried without a display and packed by `release.yml` and its rehearsal, where the packed core then opens a
  page of the runner with it (`scripts/check-bundle-page.mjs`), has an agent do all that its browser tool offers on such a page and on one
  of the web (`scripts/check-bundle-agent.mjs`, which also runs by hand against any unpacked bundle), and downloads Gecko and opens a page
  of the web with that (`scripts/check-bundle-gecko.mjs`). `servo-spike.yml` builds Servo's engine alone, by hand.
- **A new Gecko.** `dependency-audit.yml` fails on the day that Mozilla has a newer long-term version than
  `native/coy-gecko/version.json` names. `node scripts/gecko.mjs newest --write` writes it, and the pull request with that file runs
  all of the above.
- **Caches.** Only a full build on main writes the compiled-dependency caches (`core-deps-*`, `mixdogd-deps-*`); pull requests
  read them. The development `coyd` is kept in a store keyed by its inputs and by what `cargo build` is given
  (`core-select.mjs` `store_key_mixdogd_dev`, `DEV_BUILD`). The Noto fonts of the job `runtime` are kept too (`noto-fonts-*`), so that a
  day on which their server answers 503 does not stop a pull request.
  `cache-prune.yml` deletes superseded entries on main.

### Releases, `release.yml`

A merge to main publishes by itself. `scripts/ci/release-plan.mjs` decides what a run does:

| Run                                                                     | Publishes                                                                                              |
| ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| A push to main                                                          | main's tip as the next version, when something that ships changed since the last release; else nothing |
| Manual on main, with a new tag                                          | main's tip as that version                                                                             |
| Manual on main with an existing tag                                     | the commit the tag is on                                                                               |
| Manual without a tag; a pull request to the workflow or to what it runs | nothing: it builds and packs only (a rehearsal)                                                        |

`.github/release.json` holds the stage (`pre` for `vX.Y.Z-pre.N`, `preview` for `v0.Y.Z`, both marked as a pre-release and never
as the latest; `stable` for `vX.Y.Z` from 1.0.0 on) and the lowest version the next release may take. The titles of the pull
requests merged since the last version without `-pre` raise the next one, and the titles of those since the last release make its
notes.

A publication needs the full gate of its commit: after a push, main's own run of `ci.yml` for it, which the release waits for, and
in a run by hand a gate of its own. It publishes, with `SHA256SUMS`, only when every job has passed, and makes a new tag
together with the release, so a run that fails leaves none. The next push that starts a run publishes what it would have. No
version is published twice or after a newer one: the publish job looks again right before the release, so an old run started
again fails there. The builds run on Linux x64 and Windows x64 in the release profile, with no dependency cache;
`scripts/set-core-version.mjs` stamps the version in their checkouts only. Each platform has three archives, checked before
they are published:

- **`coy-core-*`**, the core's programs, native helpers, Office templates and, for Linux, the GNOME Shell extension
  (`scripts/npm-runtime-assets.mjs --from`, with the licence and the crate notices added). `coyd --version` must name the
  version, and the unpacked archive must serve on its own and run one approved turn (`scripts/check-archive-serve.mjs`,
  `scripts/check-archive-turn.mjs`). It opens what the last release and 0.1.0 have made, and they open it again after it
  (`scripts/check-update-keeps.mjs`, ADR 0032). On Linux it must also contact no host that README.md does not name
  (`scripts/check-archive-egress.mjs`).
- **`coy-spikes-*`**, the desktop spikes of ADR 0001 (S1 Hangul composition, S2 engine frames). Each runs once with `--smoke`
  on the system it was built for: Linux in Xvfb with Mesa's software Vulkan, Windows on the WARP adapter.
- **`coy-*`**, the desktop app with the core's archive under `core/`. The packed app must start its core, and the core must
  accept it (`scripts/check-desktop-bundle.mjs`).

A rehearsal reaches neither the choice of the version and the commit a publication takes, nor the wait for main's gate, nor the
step that publishes. `scripts/ci/release-publish.test.mjs` runs all three as the workflow has them, against scratch repositories.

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
   - Node lanes: `scripts/test.mjs` (`npm test`, `test:slow`, client suite) and the direct runs through `scripts/ci/node-runner.mjs`
     (Office page scripts), selected by `MIXDOG_RECEIPT=<file>`.
   - A runner a test starts for a suite whose result counts finds `MIXDOG_CHILD_RECEIPTS` and leaves a receipt in
     `<receipt>.children/`, which the check reads with its parent (no suite does so today). Runners that tests start over
     throw-away fixtures (`scripts/test-runner*.slow.test.mjs`, `node-runner.test.mjs`, `check-skips.test.mjs`) are
     deliberately synthetic: `scripts/test.mjs` drops the receipt variable from the tests' environment and only
     `node-runner.mjs` looks for the children folder, so a fixture's skips never reach a lane.
   - Standalone Rust (`native/mixdog-{computer,spawn,patch,graph,secure-desktop}`) runs through
     `scripts/ci/run-nextest.mjs`, whose receipt records nextest's own JUnit testcases and listing; the workspace partitions and
     profile legs do the same, and `run-doctest.mjs` records the doctests. `check-skips.mjs --strict` accepts no skip at
     all.

   A skipped or todo Node test and an ignored Rust test fail the job unless an exact tuple in
   `scripts/ci/coverage/exceptions.json` names it (see "Deliberate exceptions" below).

   What this does not see: a test that **returns early without reporting a skip** (`if (!existsSync(p)) return;`) counts as a
   pass and no layer here can see it; the advisory scan `scripts/ci/scan-silent-returns.mjs` points at those shapes. Lanes the gate
   does not run (the live lane) have no receipt. The Node `platforms` of an entry are only checked by the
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

- `npm run typecheck:packages` type-checks `packages/protocol-client` and
  `packages/protocol` (it needs `npm ci --prefix packages/protocol-client`).
- `npm run test:bench-tools` runs the two terminal-bench harness suites for
  the Rust core (`benchmarks/terminal-bench-2.1/harness/anthropic_oauth_preflight_rust.test.mjs`
  and `prebake-rust.test.mjs`).

## Deliberate exceptions

A test reads product source text only when the code has no surface a test can
run. Each such file carries a why-comment at its source read. A new one needs a
reason below, or a different test.

**GitHub workflow YAML** (runs only on GitHub runners):
`scripts/ci/ci-wiring.slow.test.mjs`.
