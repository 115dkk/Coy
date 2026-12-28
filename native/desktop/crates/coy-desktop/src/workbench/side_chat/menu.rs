//! Who answers: Coy's own choice first, then the providers with the models that the message field lists. The choice holds for every side chat.

use std::collections::HashMap;
use std::rc::Rc;

use coy_i18n::Arg;
use coy_presentation::models::{ModelChoice, cards};
use coy_presentation::side_chat::{SideModel, SideTalk};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, h_flex};
use gpui_kit::*;

use super::SideChatDocument;
use crate::notices::Called;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;

pub(super) const BY_COY: &str = "Chosen by Coy";

/// The models that can be picked, as the message field lists them. An agent of another program that works as a model cannot do without its tools.
struct Offer {
    models: Vec<ModelChoice>,
    names: Rc<HashMap<String, String>>,
    chosen: Option<SideModel>,
}

fn is_one(model: &ModelChoice, chosen: &SideModel) -> bool {
    model.provider == chosen.provider && model.id == chosen.model
}

/// A model by the name that the pickers have for it.
pub(super) fn name_of(model: &SideModel, cx: &App) -> SharedString {
    let called = cx.try_global::<Called>();
    let known = called.and_then(|called| called.models.iter().find(|known| is_one(known, model)));
    known.map_or_else(|| model.model.clone(), |known| known.name.clone()).into()
}

/// Coy's own choice, with the model that it is while that is known.
fn by_coy(talk: &SideTalk, cx: &App) -> SharedString {
    match talk.answers.as_ref().filter(|_| talk.model.is_none()) {
        Some(answers) => t_with(cx, "Chosen by Coy ({{model}})", &[("model", Arg::Str(&name_of(answers, cx)))]),
        None => t(cx, BY_COY),
    }
}

impl SideChatDocument {
    pub(super) fn model_menu(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let talk = &self.talk;
        let label = match (&talk.model, &talk.answers) {
            (Some(_), Some(answers)) => name_of(answers, cx),
            (None, Some(_)) => by_coy(talk, cx),
            (_, None) if talk.is_read => t(cx, "Select model"),
            _ => t(cx, BY_COY),
        };
        // One that was chosen may have no sign-in any more. Then Coy's choice steps in, and says so.
        let gone = talk.model.as_ref().zip(talk.answers.as_ref()).filter(|(chosen, answers)| chosen != answers);
        let about = match gone {
            Some((chosen, answers)) => {
                let names = [name_of(chosen, cx), name_of(answers, cx)];
                t_with(
                    cx,
                    "{{chosen}} is not available at the moment, so {{model}} answers.",
                    &[("chosen", Arg::Str(&names[0])), ("model", Arg::Str(&names[1]))],
                )
            }
            None => t(cx, "The model that answers in every side chat"),
        };
        let first = by_coy(talk, cx);
        let chosen = talk.model.clone();
        let this = cx.weak_entity();
        let words = h_flex()
            .min_w_0()
            .gap(px(4.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .child(div().min_w_0().truncate().child(label))
            .child(Icon::new(IconName::ChevronDown).size(px(12.)).flex_none().text_color(app.icon_muted));
        let trigger = Button::new("side-model").ghost().min_w_0().max_w_full().h(px(28.)).px(px(8.)).disabled(!self.reaches()).tooltip(about).child(words);
        trigger.dropdown_menu(move |menu, window, cx| {
            let called = cx.try_global::<Called>();
            let models = called.map(|called| called.models.iter().filter(|model| !model.provider.starts_with("acp-")).cloned().collect());
            let offer =
                Offer { models: models.unwrap_or_default(), names: called.map(|called| called.providers.clone()).unwrap_or_default(), chosen: chosen.clone() };
            fill(menu, &this, first.clone(), offer, window, cx)
        })
    }
}

fn fill(
    menu: PopupMenu,
    this: &WeakEntity<SideChatDocument>,
    first: SharedString,
    offer: Offer,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Offer { models, names, chosen } = offer;
    let pick = |label: SharedString, model: Option<SideModel>, is_chosen: bool| {
        let this = this.clone();
        PopupMenuItem::new(label).checked(is_chosen).on_click(move |_, _, cx| {
            // The same once more would only make the next question a new one for the provider.
            if !is_chosen {
                let _ = this.update(cx, |this, cx| this.choose(model.clone(), cx));
            }
        })
    };
    let menu = menu.item(pick(first, None, chosen.is_none())).separator();
    let line = |model: &ModelChoice| {
        let is_chosen = chosen.as_ref().is_some_and(|chosen| is_one(model, chosen));
        (SharedString::from(model.name.clone()), SideModel { provider: model.provider.clone(), model: model.id.clone() }, is_chosen)
    };
    let cards = cards(&models, &names);
    match cards.as_slice() {
        [] => menu.item(PopupMenuItem::new(t(cx, "Loading models…")).disabled(true)),
        [_] => models.iter().map(line).fold(menu.scrollable(true), |menu, (name, model, is_chosen)| menu.item(pick(name, Some(model), is_chosen))),
        cards => cards.iter().fold(menu, |menu, card| {
            let lines: Vec<_> = models.iter().filter(|model| model.provider == card.id).map(line).collect();
            let holds = lines.iter().any(|(.., is_chosen)| *is_chosen);
            let this = this.clone();
            let icon = holds.then(|| Icon::new(IconName::Check));
            menu.submenu_with_icon(icon, card.name.clone(), window, cx, move |menu, _, _| {
                lines.iter().cloned().fold(menu.scrollable(true), |menu, (name, model, is_chosen)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(name).checked(is_chosen).on_click(move |_, _, cx| {
                        if !is_chosen {
                            let _ = this.update(cx, |this, cx| this.choose(Some(model.clone()), cx));
                        }
                    }))
                })
            })
        }),
    }
}
