# mixdogd release build notes

Release version: the root `package.json` `version` (checked by `scripts/check-release-version.mjs`). Coy builds its
pre-releases with `.github/workflows/release.yml` (docs/adr/0014-ci-and-pre-releases.md): the three programs for Linux x64 and
Windows x64, one archive per platform. The desktop staging and the server bundles described below are upstream's packaging;
Coy's CI does not build them.

## Release build

- `stage-core.mjs` stages prebuilt binaries and never builds them. Each target (including Linux
  for the bootstrap and the docker e2e) is built per target in CI; no cross-compiling from Windows.
- **libvpx.** `shiguredo_libvpx = "=2026.2.0-canary.3"` (`native/core/Cargo.toml`, used by
  `mixdog-remote`, via WP-WEBRTC) has a build script that downloads a prebuilt static libvpx
  (v1.17.0) with `curl` from
  `https://github.com/shiguredo/libvpx-rs/releases/download/<crate version>/libvpx-<target>.tar.gz`
  at build time; no `--features source-build` is set. The `.sha256` file it checks the archive
  against is downloaded from the same release, so it detects a corrupt download, not a
  substituted release. **Today the release builds fetch from GitHub at build time:**
  `.github/workflows/release.yml` and `ci.yml` neither cache nor vendor the
  archive (only the cargo registry is cached). To make release builds independent
  of GitHub, the plan is:
  1. Workflow plan: the core release job restores a CI cache (`actions/cache`) of the archive
     directory keyed on the pinned crate version and target triple
     (`libvpx-2026.2.0-canary.3-<target>`), and primes it in a separate step on cache miss.
     Build with `--locked`.
  2. Fallback / hermetic builds: vendor the archive (with its checksum) in the release-assets
     store and point the crate's build at that copy; do not fetch in the build step.
  3. A version bump of the pin invalidates the cache key and must re-prime it.
     The archive holds only the library and its bindings; libvpx's licence and patent grant are in
     `LICENSES/libvpx-BSD-3-Clause.txt` (see `NOTICE.md`).
- **JS runtime (desktop and remote alike).** The core finds its interpreter and package through
  `js-runtime.json` next to `mixdogd` (`js_runtime::resolve_current`); only the manifest differs.
  - Desktop: `resources/core/js-runtime.json` points at the app executable in node mode
    (`electron: true`) and at `runtime.asar/node_modules/mixdog`.
  - Remote: each `mixdog-server-<os>-<arch>.tgz` (an asset of the GitHub release; the desktop carries only its
    manifest `server-cores/servers.json` and fetches the one a server needs) holds `mixdogd` and `payload/`: the pinned
    Node binary (`js/node`, `js/LICENSE-node`), the production package root
    (`js/pkg/node_modules/mixdog`, with `src/skill-script-entry.mjs`, the pptxgenjs authoring entry under `src/runtime/office/` and
    the production dependencies they reach) and `js-runtime.json`
    (`{"program":"js/node","packageRoot":"js/pkg/node_modules/mixdog","electron":false}`).
    `server-ensure` publishes the binary and `payload/` as one `versions/<id>/` directory, so
    install, gc and version handling stay one path. No system Node is used or installed.
  - Pins: the Node version and per-platform sha256 are in `apps/desktop/scripts/node-pin.json`;
    the package is this repository's own `package.json` and `package-lock.json` (`npm ci
    --omit=dev --ignore-scripts` per target platform), the same sources the desktop runtime.asar
    is built from. Bumping either pin changes the build id (`manifestBuild` hashes the bundle
    content), so servers reinstall.
  - Workflow plan (WP-INTEGRATE): after the per-target `mixdogd` builds, the release job runs
    `node apps/desktop/scripts/stage-core.mjs` once on a runner with network access to
    nodejs.org and the npm registry. It downloads the pinned Node archives (cache
    `actions/cache` keyed on `node-pin.json`), runs the per-platform production install and writes
    the bundles. The four server platforms are staged on one runner: nothing from the target is
    executed.
- **0700 install directory (Linux/macOS CI).** The bootstrap creates its upload directory with
  `mkdir -m 700`; that mode is a security property. Windows Git `sh` cannot apply it, so the
  `remote-bootstrap.test.mjs` shell test asserts `drwx------` on the unpacked tree only where the
  filesystem has POSIX modes. The Linux (and macOS) test job must run that test with a real `sh`
  and not skip it; a Windows-only green run does not cover this property.
- Existing standalone native crates (`mixdog-spawn`, `-patch`, `-graph`, `-computer`) keep their
  own `cargo build --locked --manifest-path` jobs.
