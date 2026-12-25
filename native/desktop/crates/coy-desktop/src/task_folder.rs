//! A task that works in a folder and on a branch of its own, so that several can work on one project without coming upon each other's half
//! finished files. The core makes the folder (`git worktree`) in its own data folder. The word is for people who know Git: the screens say
//! what it does.
//!
//! - `rules.rs` says without a window when it is offered, what the branch is called, and what is lost with a folder.
//! - `calls.rs` asks the core, and `refusal.rs` has a sentence for each of its refusals.
//! - `choice.rs` is the button of a new task, `chip.rs` that of a running one.
//! - `clearing.rs` asks before a folder is deleted, and `list.rs` is the list of all of them in the settings.
//!
//! What the shell does with them is in `shell/task_folders.rs`, and how the work gets into the project in
//! `workbench/changes_view/take_over.rs`.

pub mod calls;
pub mod chip;
pub mod choice;
pub mod clearing;
pub mod list;
pub mod refusal;
pub mod rules;

pub use rules::Own;
