//! What stands in the place of the list while GitHub cannot be asked: its program is not there, nobody is signed in, the folder has no
//! repository there, or GitHub is switched off in Coy. One sentence each, and one button where something can be done here. It goes on by
//! itself: the program is looked for while this is shown, and after a sign-in the list comes without a further press.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde_json::{Value, json};

use super::super::folder::Folder;
use super::super::side::{says, trouble};
use super::gh::{GitHub, Refusal};
use crate::connection::Core;
use crate::copy_button::CopyButton;
use crate::fonts::{self, CodeText};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

const PROGRAM: &str = "https://cli.github.com";
/// How often it is looked at whether the program is there by now, and whether the person has signed in.
const LOOK: Duration = Duration::from_secs(5);
const ASK: Duration = Duration::from_millis(800);

/// GitHub can be asked now, as far as this knows.
pub struct Ready;

impl EventEmitter<Ready> for Setup {}

/// What is under way.
enum Step {
    Nothing,
    /// Something that ends by itself, with what is said meanwhile.
    Works(&'static str),
    /// A sign-in, by its name in the core, and the code that the person enters on GitHub's page, once there is one.
    SignsIn {
        flow: String,
        code: Option<Code>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Code {
    code: String,
    page: String,
}

/// How a sign-in stands, from what the core says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SignIn {
    Starts,
    Waits(Code),
    Done,
    Cancelled,
    /// In the core's words.
    Failed(SharedString),
}

impl SignIn {
    fn of(told: &Value) -> SignIn {
        let text = |key: &str| told[key].as_str().unwrap_or_default().to_owned();
        match told["state"].as_str().unwrap_or_default() {
            "code" => SignIn::Waits(Code { code: text("code"), page: text("url") }),
            "success" => SignIn::Done,
            "cancelled" => SignIn::Cancelled,
            "error" => SignIn::Failed(text("message").into()),
            _ => SignIn::Starts,
        }
    }
}

pub struct Setup {
    folder: Folder,
    core: Option<Core>,
    step: Step,
    trouble: Option<(SharedString, Option<SharedString>)>,
    shown: bool,
    work: Option<Task<()>>,
    /// Looks for the program.
    looks: Option<Task<()>>,
}

impl Setup {
    pub fn new(folder: Folder, core: Option<Core>, cx: &mut Context<Self>) -> Setup {
        // A sign-in that nobody can finish any more ends with it.
        cx.on_release(|this, _| this.give_up()).detach();
        Setup { folder, core, step: Step::Nothing, trouble: None, shown: false, work: None, looks: None }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        // A sign-in is the core's, and went with it.
        (self.core, self.step, self.work, self.looks) = (core, Step::Nothing, None, None);
        cx.notify();
    }

    fn github(&self) -> Option<GitHub> {
        Some(GitHub::new(self.core.clone()?, self.folder.clone()))
    }

    /// `missing` says that the program is not there, for then it is looked for.
    pub fn shown(&mut self, shown: bool, missing: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown || !missing {
            self.looks = None;
        } else if self.looks.is_none() {
            self.look(cx);
        }
        match &self.step {
            // The core keeps it for ten minutes, whether somebody looks or not.
            Step::SignsIn { flow, .. } if shown && self.work.is_none() => self.follow(flow.clone(), cx),
            Step::SignsIn { .. } if !shown => self.work = None,
            _ => {}
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looks = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let Ok(Some(asking)) = this.read_with(cx, |this, _| Some(this.github()?.look_up("github/status", json!({ "refresh": true })))) else { return };
                if asking.await.is_ok_and(|status| status["installed"] == true) {
                    let _ = this.update(cx, |_, cx| cx.emit(Ready));
                    return;
                }
            }
        }));
    }

    /// Does something that ends by itself, and then the list can come.
    fn work<T: 'static>(&mut self, words: &'static str, doing: impl Future<Output = Result<T, Refusal>> + 'static, cx: &mut Context<Self>) {
        (self.step, self.trouble) = (Step::Works(words), None);
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = doing.await;
            let _ = this.update(cx, |this, cx| {
                this.step = Step::Nothing;
                match answer {
                    Ok(_) => cx.emit(Ready),
                    Err(refusal) => this.trouble = Some(refusal.words(cx)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(github) = self.github().filter(|_| matches!(self.step, Step::Nothing)) else { return };
        self.work("Installing…", github.ask("github/install", json!({})), cx);
    }

    fn switch_on(&mut self, cx: &mut Context<Self>) {
        let Some(github) = self.github().filter(|_| matches!(self.step, Step::Nothing)) else { return };
        self.work("Working…", github.switch_on(), cx);
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(github) = self.github().filter(|_| matches!(self.step, Step::Nothing)) else { return };
        (self.step, self.trouble) = (Step::Works("Starting GitHub sign-in…"), None);
        let starting = github.ask("github/login/start", json!({}));
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = starting.await;
            let _ = this.update(cx, |this, cx| {
                this.step = Step::Nothing;
                match answer {
                    Ok(told) => {
                        let flow = told["flowId"].as_str().unwrap_or_default().to_owned();
                        this.step = Step::SignsIn { flow: flow.clone(), code: None };
                        this.work = None;
                        // Nobody looks at it any more: it goes on when somebody does ([`Self::shown`]), and opens no page before.
                        if this.shown && this.hear(&SignIn::of(&told), cx) {
                            this.follow(flow, cx);
                        }
                    }
                    Err(refusal) => this.trouble = Some(refusal.words(cx)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn follow(&mut self, flow: String, cx: &mut Context<Self>) {
        self.work = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ASK).await;
                let asked = json!({ "flowId": flow });
                let Ok(Some(asking)) = this.read_with(cx, |this, _| Some(this.github()?.look_up("github/login/status", asked))) else { return };
                let answer = asking.await;
                let goes_on = this.update(cx, |this, cx| match answer {
                    Ok(told) => this.hear(&SignIn::of(&told), cx),
                    Err(refusal) => {
                        (this.step, this.trouble) = (Step::Nothing, Some(refusal.words(cx)));
                        cx.notify();
                        false
                    }
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// Whether there is more to come.
    fn hear(&mut self, told: &SignIn, cx: &mut Context<Self>) -> bool {
        let Step::SignsIn { code, .. } = &mut self.step else { return false };
        match told {
            SignIn::Starts => return true,
            SignIn::Waits(now) => {
                if code.as_ref() != Some(now) {
                    *code = Some(now.clone());
                    cx.open_url(&now.page);
                    cx.notify();
                }
                return true;
            }
            SignIn::Done => {
                self.step = Step::Nothing;
                cx.emit(Ready);
            }
            SignIn::Cancelled => self.step = Step::Nothing,
            SignIn::Failed(said) => (self.step, self.trouble) = (Step::Nothing, Some((t(cx, "Sign-in didn't finish."), Some(said.clone())))),
        }
        cx.notify();
        false
    }

    /// Whether something was under way that is given up now.
    pub fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.step, Step::SignsIn { .. }) {
            return false;
        }
        self.give_up();
        cx.notify();
        true
    }

    fn give_up(&mut self) {
        if let Step::SignsIn { flow, .. } = std::mem::replace(&mut self.step, Step::Nothing)
            && let Some(github) = self.github()
        {
            drop(github.ask("github/login/cancel", json!({ "flowId": flow })));
        }
        self.work = None;
    }

    /// The code, large, with what to do with it.
    fn code(&self, code: Option<&Code>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let cancel = widgets::button("cancel-sign-in", t(cx, "Cancel"), Look::Plain, true, app);
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.cancel(cx);
        }));
        let wait = |words: &str| h_flex().gap(px(8.)).text_color(app.text_muted).child(WorkingMark::new(app.status_running)).child(t(cx, words));
        let frame = v_flex().w_full().px(px(6.)).py(px(12.)).gap(px(12.)).text_size(app.font_ui).line_height(app.line_ui);
        let Some(Code { code, page }) = code.cloned() else { return frame.child(wait("Starting GitHub sign-in…")).child(h_flex().child(cancel)) };
        let copied = code.clone();
        let plate = h_flex()
            .w_full()
            .justify_between()
            .gap(px(4.))
            .pl(px(12.))
            .pr(px(6.))
            .py(px(8.))
            .rounded(app.radius_lg)
            .bg(app.bg_base)
            .border_1()
            .border_color(app.border)
            .child(
                div()
                    .id("code")
                    .role(Role::Label)
                    .aria_label(code.clone())
                    .text_size(px(22.))
                    .line_height(px(30.))
                    .code_font(cx)
                    .font_weight(fonts::TITLE)
                    .text_color(app.text)
                    .child(code),
            )
            .child(CopyButton::new("copy-sign-in-code", t(cx, "Copy code"), move |_| Some(copied.clone())).says_nothing());
        let again = widgets::button("open-sign-in-page", t(cx, "Open again"), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_url(&page));
        frame
            .child(div().text_color(app.text).child(t(cx, "Enter this code on the GitHub page that has opened in your browser.")))
            .child(plate)
            .child(wait("Waiting for approval on GitHub…"))
            .child(h_flex().flex_wrap().gap(px(6.)).child(again).child(cancel))
    }

    /// What is said for this reason, with the button that helps.
    pub fn draw(&self, why: &Refusal, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let frame = v_flex().w_full();
        if let Step::SignsIn { code, .. } = &self.step {
            return frame.child(self.code(code.as_ref(), app, cx));
        }
        let works = if let Step::Works(words) = &self.step { Some(*words) } else { None };
        type Does = fn(&mut Setup, &mut Context<Setup>);
        // Windows and macOS have programs that install others, and the core uses them. It cannot do it elsewhere.
        let installs = cfg!(any(windows, target_os = "macos")) && self.trouble.is_none();
        let (label, does, note): (_, Option<Does>, _) = match why {
            Refusal::NoGh if installs && cfg!(windows) => ("Install GitHub CLI", Some(Setup::install), Some("Windows installs it with winget.")),
            Refusal::NoGh if installs => ("Install GitHub CLI", Some(Setup::install), Some("Homebrew installs it.")),
            Refusal::NoGh => ("Get GitHub CLI", None, Some("As soon as it is installed, the list comes by itself.")),
            Refusal::SignIn => ("Sign in with GitHub", Some(Setup::sign_in), None),
            Refusal::Off { fixed: false } => ("Turn on", Some(Setup::switch_on), None),
            _ => ("", None, None),
        };
        let button = (!label.is_empty()).then(|| {
            let button = widgets::button("set-up", t(cx, works.unwrap_or(label)), Look::Primary, works.is_none(), app).role(Role::Button);
            let button = match does {
                _ if works.is_some() => button,
                Some(does) => button.on_click(cx.listener(move |this, _, _, cx| does(this, cx))),
                None => button.on_click(|_, _, cx| cx.open_url(PROGRAM)),
            };
            let note = note.map(|note| widgets::muted(t(cx, note), app));
            v_flex().gap(px(8.)).child(h_flex().child(button)).children(note).into_any_element()
        });
        let trouble = self.trouble.clone().map(|(words, detail)| {
            let close = cx.listener(|this: &mut Setup, _: &ClickEvent, _, cx| {
                this.trouble = None;
                cx.notify();
            });
            trouble(words, detail, None, close, app, cx)
        });
        frame.child(says(t(cx, why.key()), button, app)).children(trouble)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;
    use crate::strings::tests::untranslated;

    /// As the core told of it on 2026-12-26.
    #[test]
    fn a_sign_in_is_followed_from_its_code_to_its_end() {
        let of = |told: Value| SignIn::of(&told);
        assert_eq!(of(json!({ "flowId": "ghlogin_1_1", "state": "pending" })), SignIn::Starts);
        let code = Code { code: "7F3A-91CD".into(), page: "https://github.com/login/device".into() };
        assert_eq!(of(json!({ "flowId": "x", "state": "code", "code": "7F3A-91CD", "url": "https://github.com/login/device" })), SignIn::Waits(code));
        assert_eq!(of(json!({ "flowId": "x", "state": "success", "login": "octo", "code": "7F3A-91CD" })), SignIn::Done);
        assert_eq!(
            of(json!({ "flowId": "x", "state": "error", "message": "Login timed out after 10 minutes." })),
            SignIn::Failed("Login timed out after 10 minutes.".into())
        );
        assert_eq!(of(json!({ "flowId": "x", "state": "cancelled" })), SignIn::Cancelled);
    }

    /// Those that only another system shows, and those that are chosen.
    #[test]
    fn the_words_of_every_system_are_in_the_catalogs() {
        let words = [
            "Install GitHub CLI",
            "Get GitHub CLI",
            "Windows installs it with winget.",
            "Homebrew installs it.",
            "As soon as it is installed, the list comes by itself.",
            "Sign in with GitHub",
            "Turn on",
            "Installing…",
            "Working…",
            "Starting GitHub sign-in…",
            "Waiting for approval on GitHub…",
        ];
        assert_eq!(untranslated(words), [] as [String; 0]);
    }
}
