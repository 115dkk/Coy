# Coy

**English** | [한국어](README.ko.md)

Coy is a tool for using AI. The AI works on your computer with its files, its commands and its browser. Writing code is what Coy is built for first, and one conversation for whatever comes up is as good a use of it. Why it is made the way it is stands in [What Coy is](docs/what-coy-is.md).

Coy is forked from [Mixdog 1.5.7](https://github.com/tribgames/mixdog) and goes its own way: a native desktop app for Windows and Linux, its own names and data folder so it runs beside Mixdog, and instructions chosen per model. The core accepts direct connections from paired Android phones without a developer-run server.

The decisions behind the rebuild are in [docs/adr/](docs/adr/), and the words the project uses are defined in [CONTEXT.md](CONTEXT.md).

## Project Status

Coy publishes pre-releases only, and every version below 1.0.0 is one. They are unsigned, and any of them can change what the one before it did.

What a pre-release holds:

- **A native desktop app** on GPUI and GPUI Kit ([ADR 0001](docs/adr/0001-desktop-on-gpui-phone-on-compose.md), [ADR 0015](docs/adr/0015-desktop-keeps-mixdog-screens-on-gpui-kit.md)): the session list, the transcript, the composer, approval cards, settings for providers and appearance, and a first-run setup. It replaces Mixdog's Electron app.
- **The core and the terminal program**: `coyd`, the core the desktop and the terminal both connect to, and `coy`, the terminal program. `coyd` carries the files it reads and needs no JavaScript runtime ([ADR 0018](docs/adr/0018-coyd-carries-the-files-it-reads.md)).
- **A page tab** ([ADR 0002](docs/adr/0002-browser-engine-in-a-daemon-owned-process.md), [ADR 0040](docs/adr/0040-gecko-shows-what-servo-cannot.md)) that shows the site you are working on, or any website, beside the conversation. Servo shows it, in a fenced process of its own, and the Gecko engine opens what Servo cannot show. Coy downloads that one from Mozilla when you first want it. Coy uses no WebKit or Blink. Agents open pages in tabs of their own there, with their own sign-ins ([ADR 0055](docs/adr/0055-agents-browse-in-tabs-of-their-own.md)).
- **A way to your own Chrome, Edge or Firefox** ([ADR 0056](docs/adr/0056-a-person-shares-a-tab-of-their-own-browser.md)). An add-on offers the tab that you press it on, and you accept it in Coy for one conversation. In Firefox an agent can also ask for a site or for the tab in front ([ADR 0061](docs/adr/0061-coy-asks-once-for-the-persons-firefox.md)): you answer once, in Coy or on the phone, and Coy starts Firefox if it is closed (this needs an add-on that stays installed, and a temporary one does not). A site that you allow for good Coy opens by itself, in all three. It is off until you switch it on in the settings.
- **An Android app** ([docs/phone.md](docs/phone.md)) that goes on with your conversations at home, over a USB cable or [from another network](docs/phone.md#from-another-network), and passes files both ways.
- **Installing and updating** ([ADR 0028](docs/adr/0028-coy-installs-beside-its-older-version.md)) without an administrator, or for all accounts of a computer with one, and a way back to the version before.
- **Its own identity** ([ADR 0007](docs/adr/0007-coy-coexists-with-mixdog.md)): Coy keeps its data in `~/.coy` and never reads or changes an installed Mixdog's data. When Coy first starts and finds a Mixdog folder, it offers to copy that folder's settings, sessions and keys into its own ([ADR 0016](docs/adr/0016-mixdog-import-copies-a-quiet-folder.md)).
- **Prompt layers** per model family and per model ([ADR 0011](docs/adr/0011-user-prompt-layers-per-family-and-model.md), [docs/prompt-layers.md](docs/prompt-layers.md)).
- **Auto mode with rules you write** ([ADR 0013](docs/adr/0013-auto-mode-with-user-written-rules.md), [docs/auto-mode.md](docs/auto-mode.md)). Reasoning effort is always the one you chose; there is no automatic effort ([ADR 0012](docs/adr/0012-no-auto-reasoning-effort.md)).

What is not there yet:

- **Pages rendered for the other tools.** `web_fetch` cannot read pages that only a browser can render, and Office documents cannot be authored from HTML.
- macOS and iOS are not planned.

## Installation

Get the setup from the newest release on the [Releases page](https://github.com/115dkk/Coy/releases):

- **Windows**: run `coy-setup-win32-x64.exe`. "Only for me" needs no administrator. "For all accounts of this computer" puts Coy into `C:\Program Files\Coy`, and Windows asks for an administrator's rights then and at each update. Windows shows a SmartScreen warning because Coy is not signed: choose **More info**, then **Run anyway**.
- **Linux**: `chmod +x coy-setup-linux-x64`, then run it in a terminal. With `--all-accounts` it installs Coy into `/opt/coy` for everybody, and `sudo` asks for your password. Coy needs libxkbcommon, libxkbcommon-x11, libxcb, FreeType and a Vulkan driver. The Gecko engine needs GTK 3 and ALSA as well (`libgtk-3`, `libasound`).

The setup downloads the newest version and installs it only if it is proven to come from this repository's release workflow. From then on Coy keeps itself up to date: it downloads a new version in the background, once a day at most, and changes to it at the next start. A small mark at the lower left says when one is ready, and **Settings → About** has the choice to be told only, or not to look at all. Where Coy is there for all accounts, it downloads in the same way, and the version is installed when you press the button beside the mark. If a new version does not start twice, the one before it is used again.

To remove Coy, use **Installed apps** in Windows' settings, or run the setup again. Your data in `~/.coy` stays unless you tick the box to delete it.

### Without the setup

`coy-<version>-win32-x64.zip` and `coy-<version>-linux-x64.tar.gz` hold the same. Check the archive against `SHA256SUMS`, unpack it, and run `coy-desktop` (`coy-desktop.exe` on Windows). The app starts the core from the `core` folder beside it, so keep the two together. For the terminal, run `core/coy`.

- To update, unpack the new version into a folder of its own and run it from there. The app shows the mark at the lower left when there is one. If the core of the earlier version still runs, the app offers to let it finish its work and stop it.
- `coy-core-<version>-<platform>` holds the core and the terminal program without the desktop app.

A new pre-release comes out by itself whenever a change that goes into it is merged.

## Network use

Coy contacts a model provider only after you set it up: for your work, for its list of models and for your usage. Otherwise it contacts these hosts on its own:

- **models.dev and LiteLLM's price table** (`raw.githubusercontent.com`), for model names, context windows and prices, at start and from time to time.
- **Coy's releases on GitHub**, for a newer version. The desktop app asks `api.github.com` for the list of releases a minute after it has reached its core, and then about every four hours. An installed Coy also downloads the new version (`github.com`, which has its files under `githubusercontent.com`), by itself one a day at most. A Coy that you unpacked yourself only shows that there is one. GitHub sees the address of your network, as with every page you open, and that the program is called `Coy`; nothing else about you or the computer is sent. **Settings → About → New versions** turns all of this off.
- **The same list of releases, asked by the core**, once when it is started without the desktop app, as by `coy` in the terminal. This request also names the version that runs. Setting `"agent": {"update": {"auto": false}}` in `~/.coy/data/mixdog-config.json` turns it off.
- **The memory runtime**, a PostgreSQL build with pgvector (about 23 MB), downloaded once from Coy's releases on GitHub the first time Coy's memory is used, and checked against its SHA-256. The core does not download it at start.
- **The Gecko engine** (about 85 MB), downloaded once from Mozilla (`ftp.mozilla.org`) when you first want it in the page tab, and checked against its SHA-256.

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

Coy is licensed under the Apache License 2.0 ([LICENSE](LICENSE)), as Mixdog is. Mixdog's notices are kept in [NOTICE.md](NOTICE.md) and [LICENSES/](LICENSES/). It moves to GPL-3.0-or-later only if it has to take in code that is under the GPL ([ADR 0005](docs/adr/0005-gpl-switch-when-zed-code-lands.md)).

Mixdog is the name of tribgames' project. Coy is a separate project.

## Origin

Coy builds on the code that tribgames and the Mixdog contributors published under the Apache License 2.0.

## Sponsoring

Development can be supported through [GitHub Sponsors](https://github.com/sponsors/115dkk). The money goes to:

- AI subscriptions
- The hardware keys AI companies keep asking for
- The developer's mortgage
