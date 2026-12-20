# Coy

**English** | [한국어](README.ko.md)

Coy is a fork of [Mixdog 1.5.7](https://github.com/tribgames/mixdog), an open-source coding agent, that is being rebuilt to go its own way: a native desktop app for Windows and Linux, remote control from an Android phone without any developer-run server, and a harness chosen per model.

Nothing has been rebuilt yet. The code in this repository is still Mixdog 1.5.7 under Mixdog's names, and it still checks Mixdog's update channels, so do not install or build it expecting Coy.

The decisions behind the rebuild are in [docs/adr/](docs/adr/), and the words the project uses are defined in [CONTEXT.md](CONTEXT.md).

## Project Status

Coy forked from Mixdog on 2026-12-20. So far only the design exists: the stack was chosen and recorded in [#1](https://github.com/115dkk/Coy/pull/1).

Planned work areas:

1. Native GUI ([ADR 0001](docs/adr/0001-desktop-on-gpui-phone-on-compose.md)). The Electron desktop app is replaced with a Rust app on GPUI and GPUI Kit. Two experiments come first: whether Korean (Hangul) input composes correctly on Windows and Linux, and whether pages rendered by the browser engine can be shown at 30 frames per second. If either fails, the fallback is Qt 6 QML.
2. Browser engine ([ADR 0002](docs/adr/0002-browser-engine-in-a-daemon-owned-process.md)). No WebKit or Blink. The browser pane, Browser Use and web page rendering move to Servo in a separate process. Sites Servo cannot handle yet go to the user's own Firefox, driven over WebDriver BiDi.
3. Remote control ([ADR 0003](docs/adr/0003-direct-remote-connections-without-a-developer-relay.md)). The phone connects to the PC directly: on the same network, through a router port the app opens or the user forwards, or through a fixed address. Mixdog's relay server goes away, and so does support for iOS and macOS.
4. Harness profiles ([ADR 0006](docs/adr/0006-per-model-harness-profiles.md)). Each model gets its own prompt, tool set, timeouts and context handling, chosen by measuring on Terminal-Bench.
5. A separate identity ([ADR 0007](docs/adr/0007-coy-coexists-with-mixdog.md)). Coy gets its own names, data folder and update source, so it installs beside Mixdog without touching it.

## Features

None yet. Coy's own features start with the work areas above.

## Installation

There is nothing to install yet. Releases will appear on the [Releases page](https://github.com/115dkk/Coy/releases) once the rebuild produces something usable. Until then, if you want a working coding agent, use [Mixdog](https://github.com/tribgames/mixdog) itself.

## Documentation

- [docs/adr/](docs/adr/): one file per decision.
- [CONTEXT.md](CONTEXT.md): the words the design and the code use.
- [docs/research/](docs/research/): the research the decisions rest on, with sources.

The rest of [docs/](docs/) is Mixdog's documentation of the code as it is today.

## Building

For now the tree builds the way Mixdog does, with Node.js 22.19 or newer (or 24) and Rust 1.99.1, which `rust-toolchain.toml` pins. See [docs/development.md](docs/development.md). This changes as the rebuild lands.

## Tests

Mixdog's test suites still apply: `npm test`, `npm test --prefix apps/desktop`, and the Rust tests of the workspace under `native/core`. See [docs/testing.md](docs/testing.md).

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
