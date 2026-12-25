//! The field that says what the lists make of a line: what would happen to it, and what holds of each command in it. The core answers, and
//! nothing runs.

use coy_i18n::Arg;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;
use mixdog_protocol::command_rules::{CommandCheck, CommandDoubt, CommandList, CommandPart, CommandPartState, CommandVerdict};

use super::CommandRulesPanel;
use super::draw::{code, text_field, text_switch, whole_text};
use super::lists::{Preview, preview};
use crate::fonts::{self, CodeText};
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets;

/// More commands than these in one line are counted and not shown.
const MOST: usize = 40;

/// The command that a line is blocked for, and the rule that does it.
pub(super) fn hit(check: &CommandCheck) -> Option<(&str, &str)> {
    let part = check.parts.iter().find(|part| part.state == CommandPartState::Forbidden)?;
    Some((&part.text, part.rule.as_deref()?))
}

/// What becomes of the line, and why.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    says: &'static str,
    why: &'static str,
    /// Of how many commands how many are on the allowed list, where the sentence says so.
    counts: Option<(usize, usize)>,
}

fn outcome(check: &CommandCheck) -> Outcome {
    let of = |state: CommandPartState| check.parts.iter().filter(|part| part.state == state).count();
    let (total, allowed) = (check.parts.len(), of(CommandPartState::Allowed));
    let (says, why, counts) = match check.verdict {
        CommandVerdict::Allowed if total > 1 => ("Runs without a question", "All of its commands are on the allowed list.", None),
        CommandVerdict::Allowed => ("Runs without a question", "The command is on the allowed list.", None),
        CommandVerdict::Forbidden if total > 1 => ("Blocked", "One forbidden command is enough, and none of them runs.", None),
        CommandVerdict::Forbidden => ("Blocked", "The command is on the forbidden list.", None),
        CommandVerdict::Refused => ("Blocked", "Coy never runs this, whatever the lists say.", None),
        CommandVerdict::Neither if total == 0 => ("Goes the usual way", "There is no command in it.", None),
        CommandVerdict::Neither if allowed > 0 && allowed < total => (
            "Goes the usual way",
            "{{allowed}} of {{total}} commands are on the allowed list, and all of them have to be. Auto mode or an approval decides.",
            Some((allowed, total)),
        ),
        CommandVerdict::Neither => ("Goes the usual way", "The lists do not decide. Auto mode or an approval does.", None),
    };
    Outcome { says, why, counts }
}

fn doubt(why: CommandDoubt) -> &'static str {
    match why {
        CommandDoubt::Unfinished => "A quote or a bracket is not closed.",
        CommandDoubt::Program => "A variable or a pattern stands where the program should.",
        CommandDoubt::Output => "It writes into a file.",
        CommandDoubt::Variables => "It sets variables.",
        CommandDoubt::Construct => "It is a loop, a condition, a function or an expression.",
        CommandDoubt::Hidden => "The line does not show what it runs.",
    }
}

fn state_words(state: CommandPartState) -> &'static str {
    match state {
        CommandPartState::Allowed => "On the allowed list",
        CommandPartState::Forbidden => "On the forbidden list",
        CommandPartState::Neither => "On neither list",
        CommandPartState::Unreadable => "The allowed list does not apply",
    }
}

/// A command on one line, as the lists of the core name it.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl CommandRulesPanel {
    pub(super) fn trial(&self, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, "Try a command"));
        let about = widgets::muted(t(cx, "Paste a line to see what both lists make of it. Nothing is run."), app);
        let field = text_field("tried-line", &self.line, t(cx, "Try a command"), window, app, cx).code_font(cx);
        let answer = self.judged.line.as_ref().map(|check| self.answer(check, app, cx));
        v_flex()
            .w_full()
            .gap(px(10.))
            .child(v_flex().w_full().gap(px(4.)).child(title).child(about))
            .child(widgets::card(Vec::new(), app).px(px(12.)).py(px(12.)).gap(px(12.)).child(field).children(answer))
    }

    fn answer(&self, check: &CommandCheck, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let Outcome { says, why, counts } = outcome(check);
        let why = match counts {
            Some((allowed, total)) => t_with(cx, why, &[("allowed", Arg::Int(allowed as i64)), ("total", Arg::Int(total as i64))]),
            None => t(cx, why),
        };
        let (icon, ink) = match check.verdict {
            CommandVerdict::Allowed => (IconName::CircleCheck, app.success),
            CommandVerdict::Forbidden | CommandVerdict::Refused => (IconName::Ban, app.danger),
            CommandVerdict::Neither => (IconName::Minus, app.icon_muted),
        };
        // The rule that is being written counts, too, and is not saved yet.
        let written = self.draft(cx).filter(|draft| draft.change(&self.page).is_some());
        let written = written.map(|_| widgets::muted(t(cx, "The rule that you are writing is counted in."), app));
        let head = h_flex()
            .w_full()
            .items_start()
            .gap(px(8.))
            .child(div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(icon).size(px(16.)).text_color(ink)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, says)))
                    .child(widgets::muted(why, app))
                    .children(written),
            );
        let parts: Vec<_> = check.parts.iter().take(MOST).enumerate().map(|(at, part)| self.part(at, part, app, cx)).collect();
        let more = check.parts.len().saturating_sub(MOST);
        let more = (more > 0).then(|| widgets::muted(t_with(cx, "and {{n}} more", &[("n", Arg::Int(more as i64))]), app).pl(px(24.)));
        let reads = check.text.clone().map(|text| {
            let open = self.text_open;
            let switch = text_switch("tried-text", open, true, app, cx).on_click(cx.listener(|this, _, _, cx| {
                this.text_open = !this.text_open;
                cx.notify();
            }));
            let shown = open.then(|| whole_text(self.told(check, text), app, cx));
            v_flex().w_full().pl(px(19.)).gap(px(6.)).child(h_flex().child(switch)).children(shown)
        });
        v_flex().w_full().gap(px(8.)).child(head).child(v_flex().w_full().gap(px(4.)).children(parts).children(more)).children(reads)
    }

    /// The core's own text for this line, with the person's words in it marked.
    fn told(&self, check: &CommandCheck, text: String) -> Preview {
        let made = hit(check).map(|(part, rule)| {
            let message = self.drafted.find(CommandList::Deny, rule).map(|entry| entry.message);
            preview(Some(part), rule, &message.unwrap_or_default())
        });
        made.filter(|made| made.text == text).unwrap_or(Preview { text, own: Vec::new() })
    }

    fn part(&self, at: usize, part: &CommandPart, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (icon, ink) = match part.state {
            CommandPartState::Allowed => (IconName::Check, app.success),
            CommandPartState::Forbidden => (IconName::Close, app.danger),
            CommandPartState::Neither | CommandPartState::Unreadable => (IconName::Minus, app.icon_muted),
        };
        let list = if part.state == CommandPartState::Allowed { CommandList::Allow } else { CommandList::Deny };
        // One press leads to the rule in its list.
        let rule = part.rule.clone().map(|rule| {
            let words: SharedString = one_line(&rule).into();
            div()
                .id("by-rule")
                .min_w_0()
                .max_w_full()
                .truncate()
                .text_size(app.font_meta)
                .line_height(app.line_meta)
                .text_color(app.accent_ink)
                .code_font(cx)
                .cursor_pointer()
                .tab_index(0)
                .focus_visible(|link| link.underline())
                .hover(|link| link.underline())
                .child(words)
                .on_click(cx.listener(move |this, _, _, cx| this.lead_to(list, rule.clone(), cx)))
        });
        let says = widgets::muted(t(cx, state_words(part.state)), app).flex_none();
        let why = part.why.map(|why| widgets::muted(t(cx, doubt(why)), app).min_w_0());
        h_flex()
            .id(("part", at))
            .w_full()
            .items_start()
            .gap(px(8.))
            .child(div().w(px(16.)).h(app.line_ui).flex().items_center().justify_center().flex_none().child(Icon::new(icon).size(px(13.)).text_color(ink)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(code(one_line(&part.text).into(), app, cx).line_clamp(3).text_ellipsis())
                    .child(h_flex().w_full().min_w_0().flex_wrap().gap_x(px(8.)).child(says).children(rule).children(why)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use mixdog_protocol::command_rules::{CommandCheck, CommandDoubt, CommandPart, CommandPartState, CommandVerdict};

    use super::{doubt, hit, outcome, state_words};
    use crate::strings::tests::untranslated;

    fn check(verdict: CommandVerdict, states: &[CommandPartState]) -> CommandCheck {
        let part = |(at, state): (usize, &CommandPartState)| CommandPart {
            text: format!("c{at}"),
            state: *state,
            rule: (*state == CommandPartState::Forbidden).then(|| format!("r{at}")),
            why: None,
        };
        CommandCheck { verdict, parts: states.iter().enumerate().map(part).collect(), text: None, ignored: Vec::new() }
    }

    #[test]
    fn a_line_that_is_allowed_in_part_says_that_all_of_it_has_to_be() {
        use CommandPartState::{Allowed, Forbidden, Neither, Unreadable};
        let mixed = outcome(&check(CommandVerdict::Neither, &[Allowed, Neither, Allowed]));
        assert_eq!((mixed.says, mixed.counts), ("Goes the usual way", Some((2, 3))));
        assert_eq!(outcome(&check(CommandVerdict::Neither, &[Allowed, Unreadable])).counts, Some((1, 2)));
        assert_eq!(outcome(&check(CommandVerdict::Neither, &[Neither])).counts, None);
        assert_eq!(outcome(&check(CommandVerdict::Neither, &[])).why, "There is no command in it.");
        let blocked = check(CommandVerdict::Forbidden, &[Allowed, Forbidden, Forbidden]);
        assert_eq!((outcome(&blocked).says, hit(&blocked)), ("Blocked", Some(("c1", "r1"))));
        assert_ne!(outcome(&blocked).why, outcome(&check(CommandVerdict::Forbidden, &[Forbidden])).why);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        use CommandPartState::{Allowed, Forbidden, Neither, Unreadable};
        let states = [Allowed, Forbidden, Neither, Unreadable];
        let lines = [vec![], vec![Allowed], vec![Allowed, Allowed], vec![Forbidden], vec![Allowed, Neither]];
        let verdicts = [CommandVerdict::Allowed, CommandVerdict::Forbidden, CommandVerdict::Refused, CommandVerdict::Neither];
        let outcomes = verdicts.iter().flat_map(|verdict| lines.iter().map(|states| outcome(&check(*verdict, states)))).flat_map(|it| [it.says, it.why]);
        let doubts =
            [CommandDoubt::Unfinished, CommandDoubt::Program, CommandDoubt::Output, CommandDoubt::Variables, CommandDoubt::Construct, CommandDoubt::Hidden];
        let missing = untranslated(outcomes.chain(doubts.map(doubt)).chain(states.map(state_words)));
        assert!(missing.is_empty(), "{missing:?}");
    }
}
