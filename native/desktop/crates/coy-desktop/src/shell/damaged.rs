//! A conversation whose stored record is damaged. It takes no message, and over the message field stands why, with what can be done: the core
//! repairs it up to the damage, or, where it cannot, the conversation goes on in a new session.

use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use mixdog_app_protocol::v2::thread::{ThreadDamage, ThreadRepairResponse};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt};
use serde_json::json;

use super::*;
use crate::confirm::{Question, ask};
use crate::rewind::Told;
use crate::strings::{now_ms, t_with};
use crate::{goes_on, widgets};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    UnderWay,
    /// The core has done it, and the state without the damage is still on its way.
    Done,
    Failed,
}

/// What this window has asked for, by the session.
#[derive(Default)]
pub(super) struct Repairs(HashMap<String, Stands>);

impl Repairs {
    /// A new link knows nothing of what was on its way on the last one.
    pub(super) fn forget(&mut self) {
        self.0.clear();
    }

    /// How the last one went is of no interest once the conversation is whole.
    pub(super) fn settle(&mut self, damaged: impl Fn(&str) -> bool) {
        self.0.retain(|thread, stands| *stands == Stands::UnderWay || damaged(thread));
    }
}

/// Why nothing can be written in it.
fn locked(damage: ThreadDamage) -> &'static str {
    if damage.repairable { "You can type here once it is repaired" } else { "This conversation takes no more messages" }
}

impl Core {
    async fn repair(client: Arc<Client>, thread: String) -> Result<ThreadRepairResponse, ClientError> {
        client.call_typed("thread/repair", &json!({ "threadId": thread }), CallOptions::default()).await
    }

    /// The whole conversation, as far as it can be read, in a new session.
    async fn copy_whole(client: Arc<Client>, thread: String) -> Result<ThreadSummary, ClientError> {
        #[derive(serde::Deserialize)]
        struct Copied {
            thread: ThreadSummary,
        }
        let copied: Copied = client.call_typed("thread/fork", &json!({ "threadId": thread }), CallOptions::default()).await?;
        Ok(copied.thread)
    }
}

impl Shell {
    pub(super) fn damage_of(&self, thread: &str) -> Option<ThreadDamage> {
        self.core.as_ref()?.model.damage(thread)
    }

    pub(super) fn damaged(&self, thread: &str, cx: &App) -> Option<SharedString> {
        Some(t(cx, locked(self.damage_of(thread)?)))
    }

    /// The plate over the message field. It cannot be closed: nobody would know then why the field is locked.
    pub(super) fn damage_band(&self, thread: &str, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let damage = self.damage_of(thread)?;
        let stands = self.repairs.0.get(thread).copied();
        let busy = matches!(stands, Some(Stands::UnderWay | Stands::Done));
        let why = (stands == Some(Stands::Failed))
            .then(|| t(cx, if damage.repairable { "Repair failed. Please try again" } else { "Couldn’t continue in a new task" }));
        let told = Told { line: t(cx, "This conversation is damaged").into(), why: why.map(Into::into), about: Vec::new() };
        let label = if damage.repairable { "Repair" } else { "Continue in new session" };
        let of = thread.to_owned();
        let button = Button::new("repair")
            .ghost()
            .h(px(26.))
            .px(px(8.))
            .disabled(busy || self.blocked_reason(cx).is_some())
            .loading(busy)
            .label(t(cx, label))
            .text_size(app.font_meta)
            .on_click(cx.listener(move |this, _, window, cx| match damage.repairable {
                true => this.ask_to_repair(of.clone(), damage, window, cx),
                false => this.go_on_elsewhere(of.clone(), window, cx),
            }));
        let plate = widgets::told(&told, app).child(button.flex_none());
        let plate = plate.px(px(12.)).py(px(6.)).rounded(app.radius_lg).border_1().border_color(app.border_muted).bg(app.surface_plate);
        Some(div().w_full().pt(px(8.)).child(plate).into_any_element())
    }

    fn ask_to_repair(&mut self, thread: String, damage: ThreadDamage, window: &mut Window, cx: &mut Context<Self>) {
        let time = damage.kept_until.and_then(|at| goes_on::time(&cx.global::<I18n>().0, at, now_ms()));
        let about = match &time {
            Some(time) => t_with(cx, "Everything after {{time}} is taken out of this conversation and kept separately.", &[("time", Arg::Str(time))]),
            None => t(cx, "Everything from the damaged part on is taken out of this conversation and kept separately."),
        };
        let question = Question { title: t(cx, "Repair conversation"), about, confirm: t(cx, "Repair"), look: ButtonVariant::Primary };
        let shell = cx.entity().downgrade();
        ask(question, window, cx, move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.repair(thread, cx));
        });
    }

    fn repair(&mut self, thread: String, cx: &mut Context<Self>) {
        // Another device may have done it while the person read the question.
        let Some(core) = self.core.clone().filter(|_| self.damage_of(&thread).is_some() && self.repairs.0.get(&thread) != Some(&Stands::UnderWay)) else {
            return;
        };
        self.repairs.0.insert(thread.clone(), Stands::UnderWay);
        cx.notify();
        let repairing = core.spawn(Core::repair(core.client.clone(), thread.clone()));
        cx.spawn(async move |this, cx| {
            let Some(answer) = repairing.await else { return };
            let _ = this.update(cx, |shell, cx| {
                let stands = match answer {
                    Ok(answer) if answer.repaired => Stands::Done,
                    Ok(_) => Stands::Failed,
                    Err(error) => {
                        log::warn!("thread/repair: {error}");
                        Stands::Failed
                    }
                };
                shell.repairs.0.insert(thread, stands);
                shell.sync_composers(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn go_on_elsewhere(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.repairs.0.get(&thread) != Some(&Stands::UnderWay)) else { return };
        self.repairs.0.insert(thread.clone(), Stands::UnderWay);
        cx.notify();
        let copying = core.spawn(Core::copy_whole(core.client.clone(), thread.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let Some(copied) = copying.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.repairs.0.remove(&thread);
                match copied {
                    Ok(summary) => {
                        let new = summary.id.0.clone();
                        shell.sessions.upsert(summary);
                        if shell.shows(&thread) {
                            shell.show_session(new, window, cx);
                        } else {
                            shell.open_behind(new, window, cx);
                        }
                    }
                    Err(error) => {
                        log::warn!("thread/fork: {error}");
                        shell.repairs.0.insert(thread, Stands::Failed);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use mixdog_app_protocol::v2::thread::ThreadDamage;

    use super::{Repairs, Stands, locked};
    use crate::strings::tests::untranslated;

    #[test]
    fn how_a_repair_went_is_forgotten_once_the_conversation_is_whole() {
        let mut repairs = Repairs::default();
        for (thread, stands) in [("a", Stands::Done), ("b", Stands::Failed), ("c", Stands::Failed), ("d", Stands::UnderWay)] {
            repairs.0.insert(thread.into(), stands);
        }
        repairs.settle(|thread| thread == "c");
        let mut left: Vec<_> = repairs.0.keys().map(String::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, ["c", "d"], "one that is under way has no answer yet");
    }

    #[test]
    fn the_words_are_in_the_catalogs() {
        let both = [true, false].map(|repairable| locked(ThreadDamage { repairable, kept_until: None }));
        let keys = [
            "This conversation is damaged",
            "Repair",
            "Repair failed. Please try again",
            "Continue in new session",
            "Couldn’t continue in a new task",
            "Repair conversation",
            "Everything after {{time}} is taken out of this conversation and kept separately.",
            "Everything from the damaged part on is taken out of this conversation and kept separately.",
        ];
        assert_eq!(untranslated(keys.into_iter().chain(both)), [] as [String; 0]);
    }
}
