# Coy

**English** | [한국어](README.ko.md)

Coy is a coding agent forked from [Mixdog 1.5.7](https://github.com/tribgames/mixdog) and rebuilt to go its own way: a native desktop app for Windows and Linux, its own names and data folder so it runs beside Mixdog, and prompts and a harness chosen per model. The core accepts direct connections from paired Android phones without a developer-run server.

The decisions behind the rebuild are in [docs/adr/](docs/adr/), and the words the project uses are defined in [CONTEXT.md](CONTEXT.md).

## Project Status

Coy publishes pre-releases only. They are unsigned, and any pre-release can change what the one before it did. A Coy that you unpacked yourself does not update itself, but it shows when there is a new version.

What a pre-release holds:

- **A native desktop app** on GPUI and GPUI Kit ([ADR 0001](docs/adr/0001-desktop-on-gpui-phone-on-compose.md), [ADR 0015](docs/adr/0015-desktop-keeps-mixdog-screens-on-gpui-kit.md)): the session list, the transcript, the composer, approval cards, settings for providers and appearance, and a first-run setup. It replaces Mixdog's Electron app.
- **The core and the terminal program**: `coyd`, the core the desktop and the terminal both connect to, and `coy`, the terminal program. `coyd` carries the files it reads and needs no JavaScript runtime ([ADR 0018](docs/adr/0018-coyd-carries-the-files-it-reads.md)).
- **[Phone access](docs/phone.md)**: the core can accept a paired Android phone on your local network. Pairing requires a desktop build with **Settings → Phone** and the Android app.
- **Its own identity** ([ADR 0007](docs/adr/0007-coy-coexists-with-mixdog.md)): Coy keeps its data in `~/.coy` and never reads or changes an installed Mixdog's data. When Coy first starts and finds a Mixdog folder, it offers to copy that folder's settings, sessions and keys into its own ([ADR 0016](docs/adr/0016-mixdog-import-copies-a-quiet-folder.md)).
- **Prompt layers** per model family and per model ([ADR 0011](docs/adr/0011-user-prompt-layers-per-family-and-model.md), [docs/prompt-layers.md](docs/prompt-layers.md)).
- **Auto mode with rules you write** ([ADR 0013](docs/adr/0013-auto-mode-with-user-written-rules.md), [docs/auto-mode.md](docs/auto-mode.md)). Reasoning effort is always the one you chose; there is no automatic effort ([ADR 0012](docs/adr/0012-no-auto-reasoning-effort.md)).

What is not there yet:

- **A browser engine** ([ADR 0002](docs/adr/0002-browser-engine-in-a-daemon-owned-process.md)). Coy uses no WebKit or Blink: Servo in a separate process is coming, with the user's own Firefox for the sites Servo cannot handle yet. Until then `web_fetch` cannot read pages that only a browser can render, Office documents cannot be authored from HTML, and there is no browser pane.
- **Harness profiles per model** ([ADR 0006](docs/adr/0006-per-model-harness-profiles.md)), chosen by measuring on Terminal-Bench.
- macOS and iOS are not planned.

## Installation

Download the archive for your system from the [Releases page](https://github.com/115dkk/Coy/releases): `coy-<version>-win32-x64.zip` for Windows or `coy-<version>-linux-x64.tar.gz` for Linux. Check it against `SHA256SUMS`, unpack it, and run `coy-desktop` (`coy-desktop.exe` on Windows). The app starts the core from the `core` folder beside it, so keep the two together. For the terminal, run `core/coy`.

- Windows shows a SmartScreen warning because the programs are not signed: choose **More info**, then **Run anyway**.
- Linux needs libxkbcommon, libxkbcommon-x11, libxcb, FreeType and a Vulkan driver.
- `coy-core-<version>-<platform>` holds the core and the terminal program without the desktop app.
- To update, unpack the new version into a folder of its own and run it from there. The app shows a small mark at the lower left when there is one. A new pre-release comes out by itself whenever a change that goes into it is merged. If the core of the earlier version still runs, the app offers to let it finish its work and stop it. Your data stays in `~/.coy`.

## Network use

Coy contacts a model provider only after you set it up: for your work, for its list of models and for your usage. Otherwise it contacts these hosts on its own:

- **models.dev and LiteLLM's price table** (`raw.githubusercontent.com`), for model names, context windows and prices, at start and from time to time.
- **Coy's releases on GitHub**, for a newer version. The desktop app asks `api.github.com` for the list of releases a minute after it has reached its core, and then about every four hours. An installed Coy also downloads the new version (`github.com`, which has its files under `githubusercontent.com`), by itself one a day at most. A Coy that you unpacked yourself only shows that there is one. GitHub sees the address of your network, as with every page you open, and that the program is called `Coy`; nothing else about you or the computer is sent. **Settings → About → New versions** turns all of this off.
- **The same list of releases, asked by the core**, once when it is started without the desktop app, as by `coy` in the terminal. This request also names the version that runs. Setting `"agent": {"update": {"auto": false}}` in `~/.coy/data/mixdog-config.json` turns it off.
- **The memory runtime**, a PostgreSQL build with pgvector (about 23 MB), downloaded once from Coy's releases on GitHub the first time Coy's memory is used, and checked against its SHA-256. The core does not download it at start.

## Documentation

- [docs/adr/](docs/adr/): one file per decision.
- [CONTEXT.md](CONTEXT.md): the words the design and the code use.
- [docs/research/](docs/research/): the research the decisions rest on, with sources.

Much of the rest of [docs/](docs/) is Mixdog's documentation of the code and is being rewritten as Coy changes it.

## Building

The core is a Rust workspace in `native/core`, built with Rust 1.99.1 (`rust-toolchain.toml`):

```sh
cd native/core
cargo build -p mixdog-cli --bin coyd -p mixdog-entry --bin coy
```

The desktop is a separate workspace in `native/desktop` with its own pin, Rust 1.100.1; run cargo from that folder so rustup finds it. On Linux it needs the development packages of the libraries above.

```sh
cd native/desktop
cargo run -p coy-desktop
```

The phone's core is a third workspace, `native/phone`, on the core's Rust. `node scripts/phone/build-android.mjs` builds it for Android with the Kotlin that calls it; the head of that file says which targets and which NDK it needs. There is no app around it yet.

The scripts and the Node tests need Node.js 22.19 or newer, or 24. [docs/development.md](docs/development.md) has more, written for Mixdog.

## Tests

`npm test` runs the Node tests; `cargo test` (or `cargo nextest run`) runs the Rust tests in `native/core` and in `native/desktop`. CI runs them on Linux and Windows ([ADR 0014](docs/adr/0014-ci-and-pre-releases.md)); see [docs/testing.md](docs/testing.md) for the core's suites.

## Contributing

Contributions are paused while Coy is rebuilt from the ground up; see [CONTRIBUTING.md](CONTRIBUTING.md). Report security vulnerabilities privately as [SECURITY.md](SECURITY.md) describes.

## License

Coy is licensed under the Apache License 2.0 ([LICENSE](LICENSE)), as Mixdog is. Mixdog's notices are kept in [NOTICE.md](NOTICE.md) and [LICENSES/](LICENSES/). Coy plans to move to GPL-3.0-or-later in the commit that first brings in code from Zed ([ADR 0005](docs/adr/0005-gpl-switch-when-zed-code-lands.md)).

Mixdog is the name of tribgames' project. Coy is a separate project and is not affiliated with or endorsed by tribgames.

## Origin

Coy builds on the code that tribgames and the Mixdog contributors published under the Apache License 2.0.

## Sponsoring

Development can be supported through [GitHub Sponsors](https://github.com/sponsors/115dkk). The money goes to:

- AI subscriptions
- The hardware keys AI companies keep asking for
- The developer's mortgage
