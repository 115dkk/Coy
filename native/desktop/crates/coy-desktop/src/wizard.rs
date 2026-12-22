//! The first-run wizard (OnboardingWizard.tsx, onboarding-wizard-chrome.tsx, 21-onboarding.css): Make it yours, Pick how
//! the app looks, Connect your providers, then Finish (`config/completeOnboarding`). Skip setup asks first and marks it
//! done (`config/skipOnboarding`), as Mixdog's did; a wizard closed with the window resumes at its step.

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{Icon, IconName, IndexPath, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::account;
use crate::connection::Core;
use crate::fonts;
use crate::onboarding::{self, Advance, Profile, STEPS, Step, Wizard};
use crate::prefs::Prefs;
use crate::providers::{PanelMode, ProvidersPanel};
use crate::settings::appearance_tiles;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{Look, action, error_notice, field, muted};

/// One choice of a profile picker: the id the core stores and the label it gave (a catalog key).
#[derive(Clone)]
pub struct Choice {
    id: String,
    label: SharedString,
}

impl SelectItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

pub enum WizardEvent {
    /// Finished or skipped: onboarding is marked complete.
    Done,
}

impl EventEmitter<WizardEvent> for WizardView {}

pub struct WizardView {
    core: Core,
    wizard: Wizard,
    profile: Option<Profile>,
    title: Entity<InputState>,
    levels: Option<Entity<SelectState<Vec<Choice>>>>,
    languages: Option<Entity<SelectState<Vec<Choice>>>>,
    providers: Entity<ProvidersPanel>,
    pending: bool,
    error: Option<(SharedString, Option<SharedString>)>,
    _subscriptions: Vec<Subscription>,
}

impl WizardView {
    pub fn new(core: Core, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wizard = Wizard::resume(Prefs::get(cx).onboarding_step);
        let placeholder = t(cx, "Your name or role");
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let commit = cx.subscribe_in(&title, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit_title(window, cx);
            }
        });
        let providers = cx.new(|cx| ProvidersPanel::new(PanelMode::Wizard, Some(core.clone()), cx));
        let mut view = WizardView {
            core,
            wizard,
            profile: None,
            title,
            levels: None,
            languages: None,
            providers,
            pending: false,
            error: None,
            _subscriptions: vec![commit],
        };
        view.load_profile(window, cx);
        view
    }

    pub fn sections_changed(&mut self, cx: &mut Context<Self>) {
        self.providers.update(cx, |panel, cx| panel.sections_changed(cx));
    }

    fn load_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.core.spawn(account::get_profile(self.core.client.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let answer = read.await;
            let _ = this.update_in(cx, |view, window, cx| {
                match answer {
                    Some(Ok(value)) => view.adopt_profile(Profile::from_value(&value), window, cx),
                    Some(Err(error)) => {
                        view.error = Some((t(cx, "Couldn't load your setup."), Some(SharedString::from(account::error_text(&error)))));
                        view.adopt_profile(Profile::from_value(&Value::Null), window, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn adopt_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |state, cx| state.set_value(profile.title.clone(), window, cx));
        let mut picker = |choices: &[(String, String)], selected: &str, cx: &mut Context<Self>| {
            let items: Vec<Choice> = choices.iter().map(|(id, label)| Choice { id: id.clone(), label: t(cx, label) }).collect();
            let index = items.iter().position(|item| item.id == selected).map(IndexPath::new);
            cx.new(|cx| SelectState::new(items, index, window, cx))
        };
        let levels = picker(&profile.levels, &profile.experience_level, cx);
        let languages = picker(&profile.languages, &profile.language, cx);
        let save_level = cx.subscribe_in(&levels, window, |this, _, event: &SelectEvent<Vec<Choice>>, _, cx| {
            if let SelectEvent::Confirm(Some(id)) = event {
                this.save_profile(json!({ "experienceLevel": id }), cx);
            }
        });
        let save_language = cx.subscribe_in(&languages, window, |this, _, event: &SelectEvent<Vec<Choice>>, _, cx| {
            if let SelectEvent::Confirm(Some(id)) = event {
                this.save_profile(json!({ "language": id }), cx);
            }
        });
        self._subscriptions.extend([save_level, save_language]);
        self.levels = Some(levels);
        self.languages = Some(languages);
        self.profile = Some(profile);
    }

    fn commit_title(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = &self.profile else { return };
        let title = self.title.read(cx).value().trim().to_owned();
        if title == profile.title {
            return;
        }
        self.save_profile(json!({ "title": title }), cx);
    }

    /// `config/setProfile` with one field; the step keeps what was saved.
    fn save_profile(&mut self, patch: Value, cx: &mut Context<Self>) {
        let saving = self.core.spawn(account::set_profile(self.core.client.clone(), patch));
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = saving.await;
            let _ = this.update(cx, |view, cx| {
                match answer {
                    Some(Ok(value)) => {
                        let saved = Profile::from_value(&value);
                        if let Some(profile) = &mut view.profile {
                            profile.title = saved.title;
                            profile.language = saved.language;
                            profile.experience_level = saved.experience_level;
                        }
                    }
                    Some(Err(error)) => view.error = Some((t(cx, "Couldn't save your profile."), Some(SharedString::from(account::error_text(&error))))),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        self.wizard.go(index);
        self.remember(cx);
    }

    fn remember(&mut self, cx: &mut Context<Self>) {
        let marker = self.wizard.marker();
        Prefs::update(cx, |prefs| prefs.onboarding_step = marker);
        cx.notify();
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.profile.is_none() {
            return;
        }
        if self.wizard.step() == Step::Profile {
            self.commit_title(window, cx);
        }
        match self.wizard.advance() {
            Advance::Moved => self.remember(cx),
            Advance::Finish => self.finish(false, cx),
        }
    }

    /// Finish (`completeOnboarding`) or a confirmed skip (`skipOnboarding`): the step marker is cleared and the wizard
    /// closes once the core has marked onboarding done.
    fn finish(&mut self, skipped: bool, cx: &mut Context<Self>) {
        let client = self.core.client.clone();
        let done = self.core.spawn(async move { if skipped { account::skip_onboarding(client).await } else { account::complete_onboarding(client).await } });
        self.pending = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = done.await;
            let _ = this.update(cx, |view, cx| {
                view.pending = false;
                match answer {
                    Some(Ok(_)) => {
                        Prefs::update(cx, |prefs| prefs.onboarding_step = 0);
                        cx.emit(WizardEvent::Done);
                    }
                    Some(Err(error)) => view.error = Some((t(cx, "Couldn't finish setup."), Some(SharedString::from(account::error_text(&error))))),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn request_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let (title, description) = (t(cx, "Skip setup?"), t(cx, "You can configure providers, models, Git, themes, and output style later in Settings."));
        let (ok, cancel) = (t(cx, "Skip setup"), t(cx, "Cancel"));
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .confirm()
                .title(title.clone())
                .description(description.clone())
                .ok_text(ok.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(cancel.clone())
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.finish(true, cx));
                    true
                })
        });
    }

    fn progress(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.wizard.index();
        let bars = STEPS.iter().enumerate().map(|(index, step)| {
            let label = t_with(
                cx,
                "Go to step {{step}}: {{label}}",
                &[("step", coy_i18n::Arg::Int(index as i64 + 1)), ("label", coy_i18n::Arg::Str(&t(cx, step.label())))],
            );
            let (width, fill) = if index == current {
                (42., app.text)
            } else if index < current {
                (26., app.text.opacity(0.55))
            } else {
                (26., app.text_muted.opacity(0.28))
            };
            div()
                .id(("wizard-step", index))
                .py(px(8.))
                .cursor_pointer()
                .child(div().w(px(width)).h(px(4.)).rounded_full().bg(fill))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.pending {
                        this.go(index, cx);
                    }
                }))
        });
        let count = t_with(
            cx,
            "Setup: {{current}} of {{total}}",
            &[("current", coy_i18n::Arg::Int(current as i64 + 1)), ("total", coy_i18n::Arg::Int(STEPS.len() as i64))],
        );
        h_flex()
            .flex_none()
            .mt(px(4.))
            .gap(px(14.))
            .child(h_flex().gap(px(8.)).children(bars).child(div().ml(px(6.)).text_size(app.font_meta).text_color(app.text_muted).child(count)))
            .child(
                div()
                    .id("wizard-close")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(app.radius_md)
                    .cursor_pointer()
                    .text_color(app.icon_muted)
                    .hover(|style| style.bg(app.hover).text_color(app.text))
                    .child(Icon::new(IconName::Close).size(px(16.)))
                    .tooltip({
                        let label = t(cx, "Skip setup");
                        move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.request_skip(window, cx))),
            )
    }

    fn profile_step(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title.read(cx).value().to_string();
        let (greeting, name) = onboarding::greeting(&title);
        let greeting = match name {
            Some(name) => t_with(cx, greeting, &[("name", coy_i18n::Arg::Str(&name))]),
            None => t(cx, greeting),
        };
        let avatar = div().size(px(44.)).flex_none().rounded_full().flex().items_center().justify_center().map(|avatar| match onboarding::initial(&title) {
            Some(letter) => avatar.bg(app.accent_bg).text_color(app.accent_fg).text_size(app.font_body).font_weight(fonts::TITLE).child(letter),
            None => avatar.bg(app.hover).text_color(app.icon_muted).child(Icon::new(gpui_kit::assets::IconName::UserRound).size(px(20.))),
        });
        let label = |key: &str, hint: &str, cx: &mut Context<Self>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(div().text_size(app.font_ui).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, key)))
                .child(div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(t(cx, hint)))
        };
        let row = |left: Div, control: AnyElement| h_flex().w_full().gap(px(24.)).py(px(12.)).child(left).child(div().w(px(260.)).flex_none().child(control));
        let select = |state: &Option<Entity<SelectState<Vec<Choice>>>>, id: &'static str, cx: &mut Context<Self>| -> AnyElement {
            match state {
                Some(state) => Select::new(state).id(id).placeholder(t(cx, "Select…")).into_any_element(),
                None => div().into_any_element(),
            }
        };
        let level_label = label(
            "Experience level",
            "How much development experience do you have? This only adjusts terminology and assumed background, not response length.",
            cx,
        );
        let language_label = label("Language", "Every reply follows this language.", cx);
        let title_label = label("Profile: Title", "How you are addressed.", cx);
        let level_select = select(&self.levels, "wizard-level", cx);
        let language_select = select(&self.languages, "wizard-language", cx);
        v_flex()
            .w_full()
            .p(px(24.))
            .gap(px(8.))
            .rounded(app.radius_xl)
            .border_1()
            .border_color(app.border_muted)
            .child(
                h_flex()
                    .gap(px(14.))
                    .pb(px(8.))
                    .child(avatar)
                    .child(div().text_size(app.font_body).font_weight(fonts::TITLE).text_color(app.text).child(greeting)),
            )
            .child(row(title_label, field(&self.title, app).into_any_element()))
            .child(row(level_label, level_select))
            .child(row(language_label, language_select))
            .into_any_element()
    }
}

impl Render for WizardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let step = self.wizard.step();
        let loading = self.profile.is_none();
        let body: AnyElement = if loading {
            v_flex().w_full().h(px(240.)).items_center().justify_center().child(muted(t(cx, "Loading your configuration…"), &app)).into_any_element()
        } else {
            match step {
                Step::Profile => self.profile_step(&app, cx),
                Step::Appearance => appearance_tiles(&app, cx).into_any_element(),
                Step::Providers => self.providers.clone().into_any_element(),
            }
        };
        let last = self.wizard.is_last();
        let first = self.wizard.index() == 0;
        let busy = self.pending;
        let footer = h_flex()
            .w_full()
            .flex_none()
            .pt(px(18.))
            .gap(px(8.))
            .when(!last, |footer| {
                footer.child(
                    action("wizard-skip", t(cx, "Skip setup"), Look::Plain, !busy, &app)
                        .on_click(cx.listener(|this, _, window, cx| this.request_skip(window, cx))),
                )
            })
            .child(div().flex_1())
            .when(!first, |footer| {
                footer.child(action("wizard-back", SharedString::from(format!("← {}", t(cx, "Back"))), Look::Plain, !busy, &app).on_click(cx.listener(
                    |this, _, _, cx| {
                        if !this.pending {
                            this.wizard.back();
                            this.remember(cx);
                        }
                    },
                )))
            })
            .child({
                let label = if last { format!("✓ {}", t(cx, "Finish")) } else { format!("{} →", t(cx, "Next")) };
                action("wizard-next", label, Look::Primary, !busy && !loading, &app).on_click(cx.listener(|this, _, window, cx| this.next(window, cx)))
            });
        let _ = window;
        let card =
            v_flex()
                .w(px(980.))
                .max_w(relative(0.94))
                .min_h(px(540.))
                .max_h(px(720.))
                .px(px(34.))
                .pt(px(26.))
                .pb(px(22.))
                .rounded(app.radius_sheet)
                .border_1()
                .border_color(app.border)
                .bg(app.popup_bg)
                .shadow(vec![
                    BoxShadow { color: hsla(0., 0., 0., 0.28), offset: point(px(0.), px(12.)), blur_radius: px(28.), spread_radius: px(0.), inset: false },
                    BoxShadow { color: hsla(0., 0., 0., 0.16), offset: point(px(0.), px(2.)), blur_radius: px(6.), spread_radius: px(0.), inset: false },
                ])
                .text_size(app.font_ui)
                .line_height(app.line_ui)
                .child(
                    h_flex()
                        .w_full()
                        .flex_none()
                        .items_start()
                        .justify_between()
                        .gap(px(24.))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_size(px(29.)).line_height(px(33.)).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, step.title())))
                                .child(div().mt(px(10.)).max_w(px(640.)).text_color(app.text_muted).child(t(cx, step.subtitle()))),
                        )
                        .child(self.progress(&app, cx)),
                )
                .child(div().id("wizard-body").flex_1().min_h_0().mt(px(16.)).overflow_y_scroll().child(
                    v_flex().w_full().gap(px(20.)).child(body).children(self.error.clone().map(|(summary, detail)| error_notice(summary, detail, &app))),
                ))
                .child(footer);
        div().absolute().inset_0().flex().items_center().justify_center().bg(app.scrim).child(card)
    }
}
