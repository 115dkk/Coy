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
    let Some(page) = page.filter(|p| p.shared && command["action"] == "handle_dialog" && command["accept"] == true) else { return Ok(None) };
    let dialog = page.page_facts().pending_dialog.ok_or("no JavaScript dialog is currently open")?;
    Ok((dialog.kind != "alert").then_some(dialog))
}
