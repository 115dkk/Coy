//! Coy's desktop (ADR 0001, ADR 0015, ADR 0016, ADR 0017): the shell, the Sessions panel, the transcript, the composer
//! and the approval card, Settings (providers, appearance, about), the first-run wizard and the Mixdog import offer on
//! GPUI Kit, over the presentation model (`coy-presentation`), the theme builder (`coy-theme`) and the interface
//! catalogs (`coy-i18n`).

pub mod account;
pub mod approval;
pub mod assets;
pub mod attachments;
pub mod auto_mode;
pub mod awake;
pub mod bridge;
pub mod commands;
pub mod composer;
pub mod connection;
pub mod font_settings;
pub mod fonts;
pub mod general;
pub mod idle;
pub mod import_gate;
pub mod import_view;
pub mod layers;
pub mod model_picker;
pub mod notices;
pub mod notifications;
pub mod onboarding;
pub mod outbox;
pub mod prefs;
pub mod project;
pub mod prompt_rail;
pub mod provider_model;
pub mod providers;
pub mod question;
pub mod retention;
pub mod rows;
pub mod sessions;
pub mod settings;
pub mod shell;
pub mod smoke;
pub mod strings;
pub mod theme;
pub mod tool_words;
pub mod transcript;
pub mod usage;
pub mod verdict;
pub mod widgets;
pub mod wizard;
pub mod working_mark;
