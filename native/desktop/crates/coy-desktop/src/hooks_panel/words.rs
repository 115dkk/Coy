//! What the page of the hooks and the card over the message field call things. Somebody who never wrote a hook has to understand when one runs. Its
//! name in the file stands only in the tooltip and in the row that is opened.

use coy_presentation::hooks::{Moment, Quiet, Row, RuleAction, Runs};
use gpui_kit::{App, SharedString};

use crate::strings::t;

/// When a hook runs. A moment that Coy does not have goes by its name in the file.
pub fn when(moment: &Moment, cx: &App) -> SharedString {
    match key(moment) {
        Some(key) => t(cx, key),
        None => match moment {
            Moment::Unknown(name) => name.clone().into(),
            _ => SharedString::default(),
        },
    }
}

fn key(moment: &Moment) -> Option<&'static str> {
    Some(match moment {
        Moment::BeforeTool => "Before a tool runs",
        Moment::AfterTool => "After a tool has run",
        Moment::ToolFailed => "After a tool has failed",
        Moment::AfterTools => "After all tools of a step",
        Moment::MessageSent => "When a message is sent",
        Moment::TurnEnds => "When the agent stops",
        Moment::TurnFails => "When a turn ends with an error",
        Moment::AgentStarts => "When a sub-agent starts",
        Moment::AgentEnds => "When a sub-agent stops",
        Moment::ConversationOpens => "When a conversation opens",
        Moment::ConversationCloses => "When a conversation closes",
        Moment::BeforeCompaction => "Before the context is compacted",
        Moment::AfterCompaction => "After the context was compacted",
        Moment::FolderChanges => "When the working folder changes",
        Moment::Unknown(_) => return None,
    })
}

fn rule(action: RuleAction) -> &'static str {
    match action {
        RuleAction::Allow => "Allows the call",
        RuleAction::Ask => "Asks for approval of the call",
        RuleAction::Refuse => "Refuses the call",
        RuleAction::Change => "Changes the call",
    }
}

/// What it is, where that is no program. Of a rule it is all there is to say.
pub fn kind(runs: &Runs) -> Option<&'static str> {
    Some(match runs {
        Runs::Program(_) => return None,
        Runs::Address(_) => "Web address",
        Runs::Tool(_) => "Tool of a connected service",
        // It is also what it costs.
        Runs::Question(_) => "Asks a model each time",
        Runs::Rule(action) => rule(*action),
    })
}

/// Why it does not run, for its own row. What holds for all of them, for the folder or for the plugin is said once, above the rows.
pub fn quiet(quiet: Quiet) -> Option<&'static str> {
    match quiet {
        Quiet::AllOff | Quiet::Unanswered | Quiet::Refused | Quiet::PluginOff | Quiet::Nobody => None,
        Quiet::OtherSystem => Some("Not for the operating system of this computer"),
        Quiet::OffInFile => Some("Switched off in a hooks file"),
        Quiet::UnknownMoment => Some("Never runs, because Coy does not have this event"),
    }
}

/// The name of a hook's switch for whoever hears it and does not see the row. What it is for tells two of one program apart.
pub fn heard(row: &Row, cx: &App) -> SharedString {
    let what = row.runs.name().filter(|name| !name.is_empty()).map(SharedString::from).or_else(|| kind(&row.runs).map(|kind| t(cx, kind)));
    let parts = [Some(when(&row.moment, cx)), what, row.matcher.clone().map(SharedString::from)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ").into()
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    // `gpui_kit` has a `test` of its own.
    use super::{Moment, Quiet, RuleAction, Runs, key, kind, quiet};

    #[test]
    fn every_moment_and_every_reason_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let moments = Moment::known().map(|moment| key(&moment).expect("a moment that Coy has is said in words"));
        let rules = [RuleAction::Allow, RuleAction::Ask, RuleAction::Refuse, RuleAction::Change].map(Runs::Rule);
        let others = [Runs::Address(String::new()), Runs::Tool(String::new()), Runs::Question(String::new())];
        let kinds: Vec<_> = rules.iter().chain(&others).map(|runs| kind(runs).unwrap()).collect();
        let reasons = [Quiet::OtherSystem, Quiet::OffInFile, Quiet::UnknownMoment].map(|why| quiet(why).unwrap());
        for words in moments.chain(kinds).chain(reasons) {
            assert_ne!(ko.t(words), words);
        }
        assert_eq!((key(&Moment::Unknown("Notification".into())), kind(&Runs::Program("guard".into()))), (None, None));
    }
}
