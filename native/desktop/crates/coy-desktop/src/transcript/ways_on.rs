//! The buttons under a turn that a limit or an error has stopped, for as long as the conversation ends with it. Which there are is decided in
//! `coy_presentation::ways_on`, and what a press does in `shell/ways_on.rs`.

use coy_presentation::{Failure, Spent, Stop, StoppedBy, WayOn, last_stop};

use super::*;
use crate::goes_on;

/// What the conversation's last end offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaysOn {
    /// The stop that they are for, by its turn.
    pub turn: String,
    pub ways: Vec<WayOn>,
    /// The core can be asked for them now, and has not been for this turn.
    pub enabled: bool,
    /// Why the last one that was pressed did not go.
    pub refused: Option<SharedString>,
}

fn words(way: WayOn) -> &'static str {
    match way {
        WayOn::OtherModel => "Continue in another model",
        WayOn::WhenReset(_) => "Continue when the limit resets",
        WayOn::Now => "Continue",
        WayOn::Again => "Retry",
    }
}

/// Where the words of the failure begin, behind its sign.
const INSET: f32 = 14. + 8.;

impl TranscriptView {
    /// What stopped the turn that the conversation ends with, where it can go on.
    pub fn stop(&self) -> Option<&Stop> {
        last_stop(self.mirror.rows()).map(|(_, stop)| stop)
    }

    /// The limits that turns of the conversation have run into and that have not started anew since.
    pub fn still_spent(&self, now: i64) -> impl Iterator<Item = &Spent> {
        let stops =
            self.mirror.rows().iter().filter_map(|row| if let Row::TurnEnd { failure, .. } = row.as_ref() { failure.as_ref()?.stop.as_ref() } else { None });
        let limits = stops.filter_map(|stop| if let StoppedBy::Limit(spent) = &stop.by { Some(spent) } else { None });
        limits.filter(move |spent| spent.until.is_some_and(|until| until > now))
    }

    pub fn set_ways(&mut self, ways: Option<WaysOn>, cx: &mut Context<Self>) {
        if self.ways == ways {
            return;
        }
        let of_end = |row: &Arc<Row>, ways: &Option<WaysOn>| match row.as_ref() {
            Row::TurnEnd { failure: Some(failure), .. } => failure.stop.as_ref().zip(ways.as_ref()).is_some_and(|(stop, ways)| stop.turn == ways.turn),
            _ => false,
        };
        let changed: Vec<usize> =
            self.mirror.rows().iter().enumerate().filter(|(_, row)| of_end(row, &self.ways) || of_end(row, &ways)).map(|(at, _)| at).collect();
        self.ways = ways;
        for at in changed {
            self.rows[at].update(cx, |_, cx| cx.notify());
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(at..at + 1, cx));
        }
        cx.notify();
    }
}

impl RowView {
    pub(super) fn ways_on(&self, failure: &Failure, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let turn = &failure.stop.as_ref()?.turn;
        let ways = self.transcript.read_with(cx, |transcript, _| transcript.ways.clone()).ok().flatten().filter(|ways| ways.turn == *turn)?;
        let strings = cx.global::<I18n>().0;
        let buttons = ways.ways.iter().enumerate().map(|(at, way)| {
            let time = if let WayOn::WhenReset(at) = way { goes_on::time(&strings, *at, now_ms()) } else { None };
            let time = time.map(|time| div().text_color(app.text_muted).child(time));
            let (way, turn) = (*way, turn.clone());
            let button = widgets::button(("way-on", at), t(cx, words(way)), Look::Plain, ways.enabled, app).gap(px(8.)).children(time);
            button.when(ways.enabled, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::GoOn { turn: turn.clone(), way }, cx)))
            })
        });
        let buttons: Vec<_> = buttons.collect();
        let refused = ways.refused.map(|why| div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.danger).child(why));
        (!buttons.is_empty() || refused.is_some()).then(|| {
            let line = h_flex().w_full().flex_wrap().gap(px(8.)).children(buttons);
            v_flex().w_full().pl(px(INSET)).py(px(4.)).gap(px(6.)).child(line).children(refused)
        })
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use coy_presentation::WayOn;

    use super::words;

    #[test]
    fn the_buttons_are_in_the_catalogs() {
        let all = [WayOn::OtherModel, WayOn::WhenReset(1), WayOn::Now, WayOn::Again].map(words);
        assert_eq!(crate::strings::tests::untranslated(all), Vec::<String>::new());
        assert_eq!(all.map(|key| Strings::new(Locale::Ko).t(key).into_owned()), ["다른 모델로 계속", "한도가 풀리면 계속", "계속", "다시 시도"]);
    }
}
