use super::*;
use crate::approval::classify::origin_of_url;
use mixdog_app_protocol_host::v2::browser_engine::BrowserPendingDialog;

// Check before an approval, not only when the host is asked to act on it.
pub(super) fn check(action: Action, command: &Value, url: &str, destination: Option<&str>) -> Result<(), &'static str> {
    let site = origin_of_url(url);
    match action {
        Action::Back => Err("Go to an address of this site instead."),
        Action::Evaluate | Action::InitScript => Err("This tab belongs to the person. Run scripts only in a tab of your own."),
        Action::Navigate if destination.into_iter().chain(command["mail_link"]["url"].as_str()).any(|address| origin_of_url(address) != site) => {
            Err("This tab belongs to the person. Open other addresses in a tab of your own.")
        }
        _ => Ok(()),
    }
}

pub(super) fn question(page: Option<&PageCtx>, command: &Value) -> Result<Option<BrowserPendingDialog>, &'static str> {
    let Some(page) = page.filter(|p| p.shared && command["action"] == "handle_dialog") else { return Ok(None) };
    let dialog = page.page_facts().pending_dialog.ok_or("no JavaScript dialog is currently open")?;
    if dialog.asked_person == Some(true) {
        return Err("The person was asked this. Only they can answer it.");
    }
    Ok((command["accept"] == true && dialog.kind != "alert").then_some(dialog))
}

pub(super) const NOT_OPEN: &str = "This tab is not open in this conversation.";

pub(super) async fn action(page: &PageCtx) -> Result<tokio::sync::SemaphorePermit<'_>, RunError> {
    // This wait counts against the waiting agent's deadline, unlike its own approval.
    tokio::select! {
        biased;
        _ = page.slot.closed.cancelled() => Err(RunError::Failed(NOT_OPEN.into())),
        permit = page.slot.action.acquire() => Ok(permit.expect("semaphore is never closed")),
    }
}

/// What the card shows: the question, and below it what the agent answers to a `prompt`. The person may read any language, so no words are added.
pub(super) fn target(page: &PageCtx, dialog: &BrowserPendingDialog, command: &Value) -> String {
    let mut text = if dialog.message.trim().is_empty() { "\u{2026}".into() } else { page.redact(&dialog.message) };
    if dialog.kind == "prompt" {
        text.push_str("\n\u{2192} ");
        text.push_str(&page.redact(&crate::actions::forms::prompt_text(command)));
    }
    text
}

// Check the whole sequence before a first gesture or an approval can reach the person.
pub(super) fn supported(action: Action, command: &Value) -> bool {
    if command["includeScreenshot"] == true {
        return false;
    }
    match action {
        Action::Snapshot => matches!(crate::actions::observe::plan_snapshot(command), Ok(crate::actions::observe::SnapshotPlan::Semantic)),
        Action::Read | Action::Fill => true,
        Action::Scroll => ["snapshotId", "x", "y"].iter().all(|key| command.get(key).is_none()),
        Action::Click => {
            (!command["ref"].is_null() || !command["target"].is_null())
                && (command["button"].is_null() || command["button"] == "left")
                && (command["pointer"].is_null() || command["pointer"] == "mouse")
                && (command["modifiers"].is_null() || command["modifiers"].as_array().is_some_and(Vec::is_empty))
                && (command["doubleClick"].is_null() || command["doubleClick"] == false)
        }
        Action::Sequence => command["steps"].as_array().is_some_and(|steps| {
            steps.iter().all(|step| {
                step["action"]
                    .as_str()
                    .and_then(|name| Action::parse(&name.trim().to_ascii_lowercase()))
                    .is_some_and(|action| action != Action::Sequence && supported(action, step))
            })
        }),
        _ => false,
    }
}
