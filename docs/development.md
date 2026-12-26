# Development, configuration, and testing

## Data and configuration

Mixdog uses `~/.mixdog` as its home root and `~/.mixdog/data` for runtime data
by default.

```bash
MIXDOG_HOME=/path/to/home mixdog
MIXDOG_DATA_DIR=/path/to/data mixdog
```

File-editing locks are shared across profiles of the same OS user on one
host. They live in `%LOCALAPPDATA%\mixdog\locks` on Windows (falling back to
`%USERPROFILE%\AppData\Local\mixdog\locks` when `LOCALAPPDATA` is unset), and
`~/.mixdog/locks` on macOS/Linux. Their location does not follow `MIXDOG_HOME`,
`MIXDOG_DATA_DIR`, `MIXDOG_RUNTIME_ROOT`, or temporary-directory overrides.
No lockfile is created beside the target, avoiding MYBOX's restrictions on
dot-prefixed sibling files. Profiles retain separate settings, sign-ins and
sessions, while edits to the same file coordinate through the shared lock.

After upgrading from profile-local file locks, restart all Mixdog processes
that edit the same files. Older processes use a different lock location and
cannot coordinate with the shared namespace. These locks do not coordinate
edits between different machines syncing the same folder.

User-data backups keep the newest 40 completed snapshots per data directory.
A snapshot is completed once its `backup.json` manifest is published, and
schedule-, webhook- or workflow-only snapshots count too. If copying or
publishing fails, Mixdog removes only the directory that call reserved and
rethrows the original error. Once the manifest is published, a later pruning or
reporting error never rolls the backup back. Incomplete directories left by a
crash or a failed cleanup are neither counted nor pruned, so they can
accumulate and take disk space beyond the 40 completed backups.

Useful environment variables:

- `MIXDOG_DISABLE_MODEL_PREFETCH=1` — disable provider model prefetch.
- `MIXDOG_MODE=ship|dev` — select shipping or development diagnostics.
- `MIXDOG_DIAGNOSTICS=1` — force diagnostic trace and log output.

## Core technology

| Layer                | Stack                                                                                           |
| -------------------- | ----------------------------------------------------------------------------------------------- |
| Shared agent runtime | Rust core (`mixdogd`), shared by headless exec and Desktop                                      |
| Native code tools    | Rust, tree-sitter, and embedded ast-grep for parsing, structural queries, and rule-based checks |
| Browser automation   | Chromium and the Chrome DevTools Protocol (CDP)                                                 |
| Long-term memory     | Managed local PostgreSQL with pgvector and full-text search                                     |
| Documents            | Portable OOXML and PDF tooling, plus Microsoft Office automation on Windows                     |

These components serve different roles: native tools analyze code, database
retrieval keeps historical context selective, and provider-specific caching
reduces repeated model processing. See [Context efficiency](context-efficiency.md)
for how they work with prompt management and compaction.

## Development

```bash
npm install

npm test                       # discovered fast-lane tests
npm test -- src/runtime/office  # narrow to one path
npm run test:slow              # *.slow.test.mjs
```

The root package discovers `*.test.mjs` and `*-test.mjs` under `src/` and
`scripts/` directories. Fast, slow, and live tests run in separate lanes;
live checks need their corresponding built artifacts or services. See
[testing practices](testing.md) for details.

Main directories:

```text
src/            skills, workflows, agents, rules, and the extension host
native/         Rust core (`native/core`), search, graph, patch, and support binaries
scripts/        tests, diagnostics, benchmarks, and build scripts
benchmarks/     reproducible benchmark harnesses, results, and raw artifacts
```

### The phone lab

`scripts/phone/lab.mjs` goes the whole way of a person with a phone: it reads the QR code off the pairing screen, types the six digits of the phone there, starts a task from the phone, takes its network away, answers an approval, restarts the core, removes the phone, and kills the core under the pairing screen. The model is played by the script. CI runs it three times:

- on Linux with `coy-soft-phone`, the phone's core in a console, which shows that the PC's side is right;
- on Linux with the app as it is released, in an emulator whose camera sees the pairing screen (`.github/actions/phone-lab-app`). The emulator runs Android 16, because the camera driver of Android 17's images waits for ever for an answer of the emulator. When Android has just started and says that a part of its own does not respond, the lab taps "Wait" and notes it in its output;
- on Windows with `coy-soft-phone` and the packed bundle, where the pairing screen has a desktop of its own (`release.yml`).

The pictures of both screens are kept as an artifact of the run (`phone-lab-evidence-*`). When only the lab has changed, a manual run of `release.yml` on the branch takes the programs of an earlier run and needs minutes: `lab_run` is the number of an earlier run of `release.yml` (Windows), `app_run` that of a run of `ci.yml` (the emulator).
