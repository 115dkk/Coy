# Coy for Android

The phone's side of Coy: Kotlin and Jetpack Compose over the Rust core in `native/phone` (`docs/adr/0001`). It needs Android 12.

## Build and test

`ANDROID_HOME` names an SDK with platform 37.2 and build-tools 37.0.0; Java is 17 or later.

```sh
./gradlew :app:assembleDebug          # app/build/outputs/apk/debug/app-arm64-v8a-debug.apk, and one for the emulator
./gradlew :app:testDebugUnitTest      # everything that can be tested without a device
./gradlew :app:ktlint                 # how the Kotlin is written; ktlintFormat corrects it
```

The first builds the Rust library through `scripts/phone/build-android.mjs` (Node, `cargo`, the NDK), and again only when its sources
have changed. `-PcoyCore=<folder>` takes one that is built already: a folder with `jniLibs` and `kotlin`, as that script fills it.

| Option                                                      | What it does                                                                                                                                                                   |
| ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `-Ppictures=<folder>`                                       | keeps the pictures of every screen and state: phones and a tablet, light and dark, 100 and 200 %                                                                               |
| `-Ppicture=<pattern>`                                       | draws only those whose name has it: `talk-.*-ko-dark-100`                                                                                                                      |
| `-PrealLibrary=<folder>`                                    | runs the tests that need the Rust library for this machine: `cargo build -p coy-phone --lib` in `native/phone`                                                                 |
| `node scripts/phone/app-with-core.mjs --core … --library …` | runs the screens against a core that really runs, with a model that a script plays. `--pair`: over the gateway, from the code over a file each way to the removal of the phone |

## Where things are

- `core/`: the one place that knows the Rust library. `Cores` owns the connections, makes the edits they tell and publishes plain state;
  a list that would come out wrong is noticed and read anew. `Book` is the file of the paired
  computers, `Pairer` one pairing from its code to its end, `PhoneKey` the key in Android's Keystore. `SharedFolder` opens the files that
  are received and `Sources` those that are sent: the library reads and writes them, and none of them passes through Kotlin but
  a small share, which is copied first. `NetworkNews` says what the network costs before anything goes on over it.
- `model/`: that plain state, and what the screens make of it (`Home`, `Cells`). Nothing in it changes once it is made.
- `markdown/`: a reply as blocks. What was read stays as it is while the reply grows.
- `store/`: what outlives the app: drafts, messages that are still to go out, the last known sessions, the look, the lock. `Porter` sees to
  the files: which may move, which are asked about (`model/Files.kt` has the rules), and what is shared from other apps.
- `telling/`: what the person is told while they do not look. `Teller` decides that from plain state, `Notifications` draws it, and
  `StayService` holds the connections for as long as `stayFor` finds a reason. `FileTeller` does the same for files, and `WifiJob` has the
  phone wake the app when one of them waits for Wi-Fi.
- `words/`: the texts. Strings come from `words/*.json` beside this file and from the desktop's catalogs; `node scripts/phone/strings.mjs`
  writes the resources in all languages. `CoreText` words the core's English as the desktop does, `FileWords` and `PlanWords` what is said of
  files and of a provider's limits.
- `ui/`: the screens. They are given state and callbacks and know nothing else; `Routes` connects them to what lives longer.
  `ui/conversation/Composer` is the one field for what the person writes, in a conversation and for a new task on the first page
  (`ui/task/NewTask`). What is chosen for a task unfolds in it with the keyboard (`Keys`). `Adding` is how pictures and files come to a
  message: behind the plus, from the keyboard, the clipboard or another app. `ui/AddingRoute` goes to the phone's picker and its camera.
  `ui/files/FileLines` draws one file, for the page of the files and for the card of what an agent sent (`ui/conversation/SentCard`).
  `ui/parts/Facts` puts several facts beside each other in a line, by space and not by a sign between them; where there is one text and
  nothing else, as in a notification, `listed` has a comma. A test of `scripts/phone` refuses a middle dot.
  `ui/conversation/Usage` is the ring at the top of a conversation and its sheet: the context, its size and what is left of the plan.
  `ui/conversation/ProgressLine` is the line over the field that says how far the agent's steps are, and the sheet with all of them
  (docs/adr/0036). The same count stands in the list, and in the notification while one task works alone. Which step is in hand and when
  the work has stopped is decided in Rust, for the desktop too.
  `ui/conversation/WaysOn` is how a conversation goes on that a limit or an error has stopped: the buttons under the words that say why, the
  models to go on in, and the line over the field while the computer waits for the limit. Which ways there are is decided in Rust as well
  (`coy_presentation::ways_on`), and `Routes` knows what has become of the one that was pressed.
  `ui/hooks` has the hooks of a computer, a page among its settings that the app draws itself (`HooksScreen`), and the question about those
  of a folder over a field (`HookAsk`). `HookWatching` asks for them only while the app is in front. What runs, why it does not and whether
  there is anything to ask is decided in Rust (`coy_presentation::hooks`).
  `ui/side` is the chat beside a conversation, a page of its own: `SideRoute` watches it only while it is on the screen and the app in front,
  `Exchanges` draws the cells of `model/SideCells`, and `TaskLine` says what the agent does meanwhile. `Command` reads `/btw` in a field for a
  message.
  `ui/reader` shows a file of the computer that an answer names, or one that has changed: as lines, as what Markdown says, as a picture or as the
  pages that the computer makes of a document. `Links` leads there, and to a page of the computer (`ui/page`). `Readers` keeps what was read for as
  long as the place is on the person's way, and with it the password of a document, which nothing else has. `Pages` asks for the pages near what is
  in sight and lets the far ones go. Whether an address names a file is decided in Rust (`coy_presentation::file_links`), and so is what is shown of
  an answer once it is finished (`linked`): what is copied or sent on stays as the agent wrote it.

## With a computer, during development

A debug build reaches a core over USB. `daemon.json` in the core's data folder has the port (`core.rpc.port`), the token
(`endpoints.session.token`) and the version (`core.version`), which has to be named as it is there:

```sh
adb reverse tcp:41234 tcp:41234
adb shell am start -n dev.dkk115.coy.debug/dev.dkk115.coy.dev.DevActivity --ei port 41234 --es token … --es version …
```

A long press on the first page, or on the version under About in the settings, opens the same page by hand. A release build has none of it.
