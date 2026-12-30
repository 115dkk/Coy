//! The fonts on the Appearance page (appearance-panel.tsx `FontsGroup`): the interface font, the code font, their sizes and
//! the code font's ligatures. Every change shows at once, in the sample below and in the whole window.

use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IndexPath, h_flex, v_flex};
use gpui_kit::*;

use crate::fonts::{self, CODE_SIZES, CodeText, FontPrefs, SIZES};
use crate::prefs::Prefs;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// What the sample draws in the code font: letters that are easily confused, the joined signs, and Korean on two cells.
const SAMPLE: &str = "let 이름 = \"한글\"; // 0O 1lI => != >=\n|  한글  | code |\n|  code  | 한글 |";

#[derive(Clone)]
struct Family {
    /// Empty for the built-in one.
    name: String,
    label: SharedString,
}

impl SelectItem for Family {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.name
    }
}

type Families = Entity<SelectState<SearchableVec<Family>>>;

pub struct FontsPanel {
    interface: Families,
    code: Families,
    _subscriptions: [Subscription; 2],
}

/// The choices of one list: the built-in font first, then what the computer has, with a chosen font that it lacks.
fn families(own: (&str, SharedString), more: &[&str], installed: &[String], chosen: Option<&String>) -> Vec<Family> {
    let named = |name: &String| Family { name: name.clone(), label: SharedString::from(name.clone()) };
    let first = Family { name: String::new(), label: own.1 };
    let listed: Vec<String> = more.iter().map(|name| (*name).to_owned()).collect();
    let rest = installed.iter().filter(|name| *name != own.0 && !name.starts_with('.') && *name != fonts::CODE && !listed.contains(name));
    let missing = chosen.filter(|name| !installed.contains(name) && !listed.contains(name));
    std::iter::once(first).chain(listed.iter().map(named)).chain(missing.map(named)).chain(rest.map(named)).collect()
}

impl FontsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = Prefs::get(cx).fonts.clone();
        let mut list = |items: Vec<Family>, chosen: &Option<String>, cx: &mut Context<Self>| {
            let at = items.iter().position(|family| family.name == chosen.as_deref().unwrap_or_default()).map(IndexPath::new);
            cx.new(|cx| SelectState::new(SearchableVec::new(items), at, window, cx).searchable(true))
        };
        let own = ["Pretendard", "JetBrains Mono + Sarasa Mono K"].map(|fonts| SharedString::from(format!("{} ({fonts})", t(cx, "Default"))));
        let interface = list(families((fonts::INTERFACE, own[0].clone()), &[], &[], saved.interface.as_ref()), &saved.interface, cx);
        let code = list(families((fonts::CODE, own[1].clone()), &[fonts::SARASA], &[], saved.code.as_ref()), &saved.code, cx);
        let chosen = |event: &SelectEvent<SearchableVec<Family>>| match event {
            SelectEvent::Confirm(Some(name)) => Some(Some(name.clone()).filter(|name| !name.is_empty())),
            _ => None,
        };
        let subscriptions = [
            cx.subscribe(&interface, move |_, _, event, cx| {
                if let Some(name) = chosen(event) {
                    fonts::change(cx, |fonts| fonts.interface = name);
                }
            }),
            cx.subscribe(&code, move |_, _, event, cx| {
                if let Some(name) = chosen(event) {
                    fonts::change(cx, |fonts| fonts.code = name);
                }
            }),
        ];
        let panel = FontsPanel { interface, code, _subscriptions: subscriptions };
        // Asking for every name takes Windows a third of a second or more, so the page stands before its lists are full.
        let system = cx.text_system().clone();
        let names = cx.background_executor().spawn(async move { system.all_font_names() });
        cx.spawn_in(window, async move |this, cx| {
            let names = names.await;
            let _ = this.update_in(cx, |panel, window, cx| panel.fill(&names, own, window, cx));
        })
        .detach();
        panel
    }

    pub(crate) fn fill(&mut self, installed: &[String], [interface, code]: [SharedString; 2], window: &mut Window, cx: &mut Context<Self>) {
        let saved = Prefs::get(cx).fonts.clone();
        let mut fill = |list: &Families, items: Vec<Family>, chosen: Option<String>| {
            list.update(cx, |list, cx| {
                list.set_items(SearchableVec::new(items), window, cx);
                list.set_selected_value(&chosen.unwrap_or_default(), window, cx);
            });
        };
        fill(&self.interface, families((fonts::INTERFACE, interface), &[], installed, saved.interface.as_ref()), saved.interface);
        fill(&self.code, families((fonts::CODE, code), &[fonts::SARASA], installed, saved.code.as_ref()), saved.code);
        cx.notify();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        fonts::change(cx, |fonts| *fonts = FontPrefs::default());
        for list in [&self.interface, &self.code] {
            list.update(cx, |list, cx| list.set_selected_value(&String::new(), window, cx));
        }
        cx.notify();
    }
}

/// A number with a button on either side of it.
fn stepper(id: &'static str, value: String, [down, up]: [bool; 2], app: &AppTheme, cx: &App, change: fn(&mut App, i32)) -> Div {
    let button = |name: &'static str, sign: &'static str, enabled: bool, step: i32| {
        widgets::action(SharedString::from(format!("{id}-{name}")), SharedString::new_static(sign), Look::Plain, enabled, app)
            .aria_label(t(cx, name))
            .on_click(move |_, _, cx| change(cx, step))
    };
    h_flex()
        .gap(px(8.))
        .child(button("Decrease", "−", down, -1))
        .child(div().min_w(px(48.)).text_center().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(value))
        .child(button("Increase", "+", up, 1))
}

impl Render for FontsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let saved = Prefs::get(cx).fonts.clone();
        let list = |state: &Families, id: &'static str, cx: &App| {
            div().w(px(280.)).child(Select::new(state).id(id).accessibility_label(t(cx, id)).search_placeholder(t(cx, "Search fonts")))
        };
        let changed = saved != FontPrefs::default();
        let rows = [
            widgets::setting(t(cx, "UI font"), None, list(&self.interface, "UI font", cx), false, &app),
            widgets::setting(t(cx, "Code font"), None, list(&self.code, "Code font", cx), false, &app),
            widgets::setting(
                t(cx, "UI size"),
                Some(if cfg!(target_os = "macos") { "⌘ +, −, 0" } else { "Ctrl +, −, 0" }.into()),
                stepper("ui-size", format!("{}%", saved.size), [saved.size > *SIZES.start(), saved.size < *SIZES.end()], &app, cx, |cx, step| {
                    fonts::step(cx, step);
                }),
                false,
                &app,
            ),
            widgets::setting(
                t(cx, "Code size"),
                None,
                stepper(
                    "code-size",
                    format!("{}px", saved.code_size),
                    [saved.code_size > *CODE_SIZES.start(), saved.code_size < *CODE_SIZES.end()],
                    &app,
                    cx,
                    |cx, step| fonts::change(cx, |fonts| fonts.code_size = fonts.code_size.saturating_add_signed(step as i16)),
                ),
                false,
                &app,
            ),
            widgets::setting(
                t(cx, "Code ligatures"),
                Some(t(cx, "Combines symbols like => and != in supported fonts.")),
                Switch::new("ligatures").checked(saved.ligatures).on_click(|on: &bool, _, cx| fonts::change(cx, |fonts| fonts.ligatures = *on)),
                true,
                &app,
            ),
        ];
        let sample = v_flex()
            .w_full()
            .gap(px(8.))
            .p(px(16.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .text_color(app.text)
            .child(div().text_size(app.font_reply).line_height(app.line_prose).child(t(cx, "The quick brown fox jumps over the lazy dog.")))
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(app.radius_md)
                    .bg(app.code_surface)
                    .text_color(app.code_ink)
                    .text_size(app.font_code)
                    .line_height(relative(1.6))
                    .code_font(cx)
                    .child(SAMPLE),
            );
        v_flex()
            .w_full()
            .gap(px(12.))
            .child(
                v_flex()
                    .gap(px(4.))
                    .child(div().text_size(app.font_body).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, "Fonts")))
                    .child(widgets::muted(t(cx, "Characters that a font lacks are shown in the built-in one."), &app)),
            )
            .child(widgets::card(rows.into(), &app))
            .child(sample)
            .child(
                h_flex().child(
                    widgets::action("fonts-reset", t(cx, "Reset to defaults"), Look::Plain, changed, &app)
                        .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Family, families};
    use crate::fonts;

    fn names(list: &[Family]) -> Vec<(&str, &str)> {
        list.iter().map(|family| (family.name.as_str(), family.label.as_ref())).collect()
    }

    #[test]
    fn the_built_in_font_comes_first_and_a_chosen_font_stays_listed() {
        let installed = [".Hidden", "Coy Mono", "Fira Code", "Pretendard", "Sarasa Mono K"].map(str::to_owned);
        let code = families((fonts::CODE, "Default".into()), &[fonts::SARASA], &installed, None);
        assert_eq!(names(&code), [("", "Default"), ("Sarasa Mono K", "Sarasa Mono K"), ("Fira Code", "Fira Code"), ("Pretendard", "Pretendard")]);
        let gone = "Gone Sans".to_owned();
        let interface = families((fonts::INTERFACE, "Default".into()), &[], &installed, Some(&gone));
        assert_eq!(names(&interface).iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["", "Gone Sans", "Fira Code", "Sarasa Mono K"]);
    }
}
