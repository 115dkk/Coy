//! What the window does for conversations that come over from other apps (`import_talks.rs`): it opens the dialog, says how an import has ended that
//! nobody was looking at, and shows the sessions once they are here.

use super::*;
use crate::import_talks::{self, Imports, Job, State, words};
use crate::widgets::{self, Look};

/// Shows the list of the sessions.
pub fn show_sessions(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        if let Some(shell) = windows::shell(cx) {
            shell.update(cx, |shell, cx| shell.show_sessions(window, cx));
        }
    });
}

/// How an import has ended, and what is to be known beside that.
fn told(job: &Job) -> (&'static str, Option<&'static str>) {
    match job.state {
        State::Stopped => ("Import stopped", Some("Imported {{count}} conversations")),
        _ if job.error_code.is_some() => ("Import failed", job.error_code.as_deref().map(words)),
        _ if job.imported == 0 && job.failed > 0 => ("Import failed", None),
        _ => ("Imported {{count}} conversations", None),
    }
}

impl Shell {
    fn show_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_archive = false;
        self.show_page(Page::Sessions, cx);
        self.bench.update(cx, |bench, cx| {
            if bench.side() != Some(Side::Sessions) {
                bench.press(Side::Sessions, window, cx);
            }
        });
        self.focus_message(window, cx);
    }

    /// The line about an import that has ended while no dialog showed it.
    pub(super) fn import_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let imports = Imports::shared(cx);
        let job = imports.read(cx).to_tell()?;
        let (title, detail) = told(job);
        let some_failed = (job.failed > 0 && job.imported > 0).then_some(("{{count}} could not be imported", job.failed));
        let detail = some_failed.or(detail.map(|detail| (detail, job.imported)));
        let all_well = job.state == State::Completed && job.failed == 0;
        let count = |words: &str, count: u64| t_with(cx, words, &[("count", Arg::Int(count as i64))]);
        let (title, detail) = (count(title, job.imported), detail.map(|(words, number)| count(words, number)));
        let sign = match all_well {
            true => Icon::new(IconName::Check).size(px(14.)).text_color(app.success),
            false => Icon::new(IconName::TriangleAlert).size(px(14.)).text_color(app.warning),
        };
        let look = widgets::button("import-look", t(cx, "Show details"), Look::Plain, true, app).flex_none();
        let look = look.on_click(cx.listener(|_, _, window, cx| import_talks::open(window, cx)));
        let close = workbench::side::small_button("close-import", IconName::Close, t(cx, "Close"), true, app);
        let close = close.on_click(move |_, _, cx| imports.update(cx, |imports, cx| imports.is_seen(cx)));
        let ways = h_flex().flex_none().gap(px(6.)).child(look).child(close);
        Some(banner_with(app, sign.into_any_element(), title, detail, Some(ways.into_any_element())))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::told;
    use crate::import_talks::{Job, State};
    use crate::strings::tests::untranslated;

    #[test]
    fn the_end_of_an_import_is_told_in_a_few_words() {
        let job = |state: State, imported: u64, failed: u64, code: Option<&str>| {
            let job: Job = serde_json::from_value(json!({ "jobId": "j", "imported": imported, "failed": failed, "errorCode": code })).unwrap();
            Job { state, ..job }
        };
        let all = [
            told(&job(State::Completed, 3, 1, None)),
            told(&job(State::Completed, 0, 2, None)),
            told(&job(State::Stopped, 1, 0, None)),
            told(&job(State::Failed, 0, 0, Some("noModelRoute"))),
        ];
        let titles = ["Imported {{count}} conversations", "Import failed", "Import stopped", "Import failed"];
        assert_eq!(all.map(|(title, _)| title), titles);
        assert_eq!(all[3].1, Some("Connect a model in Settings → Providers first."));
        assert_eq!(untranslated(titles.into_iter().chain(all.iter().filter_map(|(_, detail)| *detail)).chain(["{{count}} could not be imported"])), [""; 0]);
    }
}
