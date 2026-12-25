//! `coy-desktop`: windows titled "Coy" over the local core, which it finds or starts.
// A release build on Windows is a window program: started from Explorer it opens no console window beside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use coy_desktop::assets::CoyAssets;
use coy_desktop::program::Program;
use coy_desktop::updates::start;
use coy_desktop::{APP_ID, ends, fonts, leaving, smoke, standby, strings, theme, visits, windows, working_mark};
use gpui_kit::*;

/// The root package manifest: its version is the release version, which the core's version gate compares (the core's
/// workspace version is the same by rule, scripts/check-release-version.mjs).
const PACKAGE: &str = include_str!("../../../../../package.json");

fn release_version() -> &'static str {
    let manifest: serde_json::Value = serde_json::from_str(PACKAGE).expect("the root package.json reads");
    let version = manifest["version"].as_str().expect("the root package.json has a version");
    Box::leak(version.to_owned().into_boxed_str())
}

/// Log lines to stderr when `COY_DESKTOP_LOG` names a level (`error`, `warn`, `info`, `debug`).
struct StderrLog(log::LevelFilter);

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.0
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

fn install_log() {
    let Some(level) = std::env::var("COY_DESKTOP_LOG").ok().and_then(|level| level.parse::<log::LevelFilter>().ok()) else { return };
    if log::set_boxed_logger(Box::new(StderrLog(level))).is_ok() {
        log::set_max_level(level);
    }
}

fn main() {
    install_log();
    // `--pairing-screen`: the core started this program to have a phone connected (pairing_screen.rs). No core is looked for.
    if std::env::args_os().skip(1).any(|arg| arg == coy_desktop::pairing_screen::ARGUMENT) {
        if let Err(error) = coy_desktop::pairing_screen::run() {
            eprintln!("the pairing screen did not come up: {error}");
            std::process::exit(1);
        }
        return;
    }
    // `--smoke`: the release job's check of a packed desktop (smoke.rs).
    if std::env::args_os().skip(1).any(|arg| arg == "--smoke") {
        smoke::start();
    }
    mixdog_rt::set_app_version(release_version());
    // Which of the versions that lie here this is (docs/adr/0028). Arguments that it does not know, such as those of a later starter, are passed
    // over.
    let here = start::look_around(release_version());
    // The later starts that this one takes over (docs/adr/0033). One that hands over itself ends in here. The check of a release is in nobody's way.
    let later = (!smoke::active()).then(|| start::go_in(here));
    // Without a window, to wait in the tray: at the sign-in to the computer, or after an update of a Coy that waited.
    let hidden = std::env::args_os().skip(1).any(|arg| arg == coy_home::WAITS);
    let locale = strings::system_locale();
    // What becomes of the program when its last window closes is for `standby.rs` to say.
    let app = gpui_kit::application().with_assets(CoyAssets).with_quit_mode(QuitMode::Explicit);
    let app = if hidden { app.with_windowing(WindowingRequest::Headless) } else { app };
    app.run(move |cx: &mut App| {
        // Without a display it would run on, with a window that nobody can see. The check of a release wants no more than that.
        if hidden {
            windows::rests_already(cx);
        } else if cx.graphical_environment().is_none() && !smoke::active() {
            start::end_without_a_display();
        }
        gpui_kit::init(cx);
        strings::install(locale, cx);
        working_mark::init(cx);
        // Windows shows the notifications of a program that it knows by an id and a name (ADR 0007, desktop identifiers).
        cx.set_app_identity(APP_ID, "Coy");
        cx.set_global(coy_desktop::prefs::Prefs::load());
        coy_desktop::workbench::page::open_the_web(!coy_desktop::prefs::Prefs::get(cx).web_in_browser);
        cx.set_global(coy_desktop::drafts::Drafts::load());
        fonts::install(cx);
        theme::apply(coy_theme::Mode::Dark, cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                standby::last_window_closed(cx);
            }
        })
        .detach();
        leaving::begin(cx);
        ends::follow(cx);
        // What Mixdog has left is asked about in a window.
        let hidden = hidden && Program::of(cx).read(cx).import().is_none();
        standby::begin(hidden, cx);
        let opening = (!hidden).then(|| windows::open_as_they_were(None, cx));
        cx.spawn(async move |cx| {
            let is_there = match opening {
                Some(opening) => opening.await.is_some(),
                None => true,
            };
            if is_there {
                start::can_be_reached();
                visits::welcome(later, cx).await;
            } else {
                cx.update(leaving::at_once);
            }
        })
        .detach();
        if !hidden {
            cx.activate(true);
        }
    });
    start::end();
}
