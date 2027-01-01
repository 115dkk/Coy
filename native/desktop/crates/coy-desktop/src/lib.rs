//! Coy's desktop (ADR 0001, ADR 0015, ADR 0016, ADR 0017): the shell, the Sessions panel, the transcript, the composer
//! and the approval card, Settings (providers, appearance, about), the first-run wizard and the Mixdog import offer on
//! GPUI Kit, over the presentation model (`coy-presentation`), the theme builder (`coy-theme`) and the interface
//! catalogs (`coy-i18n`).

/// The name by which the systems know the desktop (ADR 0007, desktop identifiers).
pub const APP_ID: &str = "io.github._115dkk.coy.desktop";

pub mod about_you;
pub mod account;
pub mod agents;
pub mod agents_browser;
pub mod allotment;
pub mod approval;
pub mod assets;
pub mod attachments;
pub mod auto_mode;
pub mod automations;
pub mod awake;
pub mod base_instructions;
pub mod browser_page;
pub mod cache_line;
pub mod checkup;
pub mod command_card;
pub mod command_rules;
pub mod command_shell;
pub mod commands;
pub mod composer;
pub mod confirm;
pub mod connection;
pub mod context_page;
pub mod context_settings;
pub mod context_size;
pub mod conversation_width;
pub mod copy_button;
pub mod dictation;
pub mod drafts;
pub mod ends;
pub mod extensions;
pub mod find_bar;
pub mod font_settings;
pub mod fonts;
pub mod found;
pub mod gecko_settings;
pub mod general;
pub mod goal_strip;
pub mod goes_on;
pub mod hooks_panel;
pub mod idle;
pub mod import_gate;
pub mod import_talks;
pub mod import_view;
pub mod instructions;
pub mod last_window;
pub mod layers;
pub mod leaving;
pub mod limits;
pub mod local_models;
pub mod mcp;
pub mod memory;
pub mod mentions;
pub mod model_picker;
pub mod model_scope;
pub mod network;
pub mod notices;
pub mod notifications;
pub mod onboarding;
pub mod outbox;
pub mod own_browsers;
pub mod own_folders;
pub mod pairing_screen;
pub mod palette;
pub mod phone_settings;
pub mod plan_line;
pub mod plugins;
pub mod prefs;
pub mod program;
pub mod project;
pub mod prompt_cache;
pub mod prompt_rail;
pub mod provider_model;
pub mod providers;
pub mod question;
pub mod quick_open;
pub mod resume_setting;
pub mod retention;
pub mod rewind;
pub mod rows;
pub mod run_strip;
pub mod run_words;
pub mod search_field;
pub mod sent_words;
pub mod session_search;
pub mod settings;
mod setup;
pub mod shell;
pub mod sign_ins;
pub mod silent;
pub mod skills;
pub mod small_window;
pub mod smoke;
pub mod standby;
pub mod start_line;
pub mod step_ring;
pub mod steps_strip;
pub mod storage;
pub mod strings;
pub mod task_folder;
pub mod terminal_command;
pub mod theme;
pub mod tool_words;
pub mod transcript;
pub mod typed;
pub mod ultracode_settings;
pub mod updates;
pub mod usage;
pub mod usage_page;
pub mod used;
pub mod verdict;
pub mod visits;
pub mod wait_strip;
pub mod when_stopped;
pub mod widgets;
pub mod windows;
pub mod wizard;
pub mod workbench;
pub mod working_mark;

/// Every source file of the app, for the tests that look through them.
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "a test may wait")]
fn sources(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let paths = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { sources(&path) } else { vec![path] }).collect()
}
