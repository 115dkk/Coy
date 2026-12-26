//! What each step says and which buttons it has, in the person's language.

use coy_i18n::Strings;
use gpui_kit::SharedString;

use super::conversation::{Phone, Press, Reason, Step};

/// The key that leaves, as it is printed on keyboards.
pub const ESC: &str = "Esc";

/// A button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub label: SharedString,
    /// What it says from the press to the core's answer, where that can take a moment. Its place is kept from the beginning.
    pub meanwhile: Option<SharedString>,
    pub press: Press,
    /// The one that leads on, with the accent.
    pub leads: bool,
}

/// What stands beside the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Figure {
    /// The computer and the phone.
    Devices(Bond),
    Code {
        /// Over the code once it ran out: what happened, and the way to a new one.
        renew: Option<(SharedString, Action)>,
    },
    /// The fields for the six digits, and a keypad for them.
    Digits,
}

/// What the drawing of the two devices says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bond {
    /// The phone looks at the code on the screen.
    Looking,
    Made,
    /// A cable goes from one to the other.
    Plugged,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub title: SharedString,
    pub lead: Option<SharedString>,
    /// The lead says that something was wrong.
    pub wrong: bool,
    /// The phone it is about, by the name and the model it gave itself.
    pub phone: Option<Phone>,
    pub steps: Vec<SharedString>,
    /// A quiet line at the foot of the text.
    pub note: Option<SharedString>,
    pub figure: Figure,
    pub way_out: SharedString,
    /// The key that takes the last digit away.
    pub erase: SharedString,
    pub actions: Vec<Action>,
}

fn action(label: SharedString, press: Press, leads: bool) -> Action {
    Action { label, meanwhile: None, press, leads }
}

impl Page {
    pub fn of(step: &Step, strings: &Strings) -> Page {
        let t = |text: std::borrow::Cow<'_, str>| SharedString::from(text.into_owned());
        let cancel = t(strings.t("Cancel"));
        let back = t(strings.t("Return to my desktop"));
        let erase = t(strings.t("Delete"));
        let cable = action(t(strings.t("Connect with a USB cable")), Press::Cable, false);
        let new_code = action(t(strings.t("Make a new code")), Press::NewCode, true);
        match step {
            Step::Intro => Page {
                title: t(strings.t("Connect your phone")),
                lead: Some(t(strings.t("Your windows are covered while you connect. They stay open, just as you left them."))),
                wrong: false,
                phone: None,
                steps: vec![
                    t(strings.t("Connect the phone to the same network (Wi-Fi) as this computer. A USB cable works as well.")),
                    t(strings.t("On the next screen, scan the code with Coy on the phone.")),
                    t(strings.t("Type the number that then appears on the phone here.")),
                ],
                note: Some(t(strings.t("If you did not start this yourself, press Cancel."))),
                figure: Figure::Devices(Bond::Looking),
                way_out: cancel,
                erase,
                actions: vec![action(t(strings.t("Continue")), Press::Start, true)],
            },
            Step::Code { expired, .. } => Page {
                title: t(strings.t("Scan this code with your phone")),
                lead: None,
                wrong: false,
                phone: None,
                steps: vec![
                    t(strings.t("Open Coy on the phone and choose to connect a computer.")),
                    t(strings.t("Point the phone’s camera at the code.")),
                    t(strings.t("A number appears on the phone. Type it here.")),
                ],
                note: Some(t(strings.t("Coy never asks you to send this code to anyone. Scan it only with your own phone."))),
                figure: Figure::Code { renew: expired.then(|| (t(strings.t("The two minutes for this code are over.")), new_code)) },
                way_out: cancel,
                erase,
                // One button beside the way out: a second would take a row from the code on a small screen.
                actions: if *expired { Vec::new() } else { vec![cable] },
            },
            Step::Cable { code } => Page {
                title: t(strings.t("Connect the phone with a USB cable")),
                lead: None,
                wrong: false,
                phone: None,
                steps: vec![
                    t(strings.t("Plug the phone into this computer with a USB cable.")),
                    t(strings.t("Turn on USB tethering on the phone. [Connect with a USB cable] in Coy on the phone opens the page for it.")),
                    t(strings.t("Once the phone is connected, the code appears here.")),
                ],
                note: Some(t(strings.t("While USB tethering is on, this computer can use the phone’s mobile data for the internet."))),
                figure: Figure::Devices(Bond::Plugged),
                way_out: cancel,
                erase,
                actions: if *code { vec![action(t(strings.t("Back to the code")), Press::NewCode, false)] } else { Vec::new() },
            },
            Step::Digits { phone, again } => Page {
                title: t(strings.t("Type the number shown on the phone")),
                lead: Some(if *again {
                    t(strings.t("The phone shows another number. Look at it and type it again."))
                } else {
                    t(strings.t("Coy on the phone shows six digits. Type them here."))
                }),
                wrong: *again,
                phone: Some(phone.clone()),
                steps: Vec::new(),
                note: Some(t(strings.t("If the phone shows no number, press Cancel and start again."))),
                figure: Figure::Digits,
                way_out: cancel,
                erase,
                actions: vec![Action { meanwhile: Some(t(strings.t("Connecting…"))), ..action(t(strings.t("Connect")), Press::Connect, true) }],
            },
            Step::Paired(phone) => Page {
                title: t(strings.t("Your phone is connected")),
                lead: Some(t(strings.t("From it you can now go on with your conversations, start tasks and answer approvals."))),
                wrong: false,
                phone: Some(phone.clone()),
                steps: Vec::new(),
                note: Some(t(strings.t("You can remove it at any time in Settings, under Phone."))),
                figure: Figure::Devices(Bond::Made),
                way_out: back,
                erase,
                actions: Vec::new(),
            },
            Step::Ended(reason) => {
                let (title, lead) = match reason {
                    Reason::Different => (
                        t(strings.t("The phone was not connected")),
                        t(strings.t("The numbers differed, so Coy did not let the phone in. You can start again from Settings, under Phone.")),
                    ),
                    Reason::Left => (
                        t(strings.t("The phone went away")),
                        t(strings.t("Coy was closed on the phone, or it lost the network. You can go on with a new code.")),
                    ),
                    // A code that ran out stays on the screen: the core has no other time for this reason.
                    Reason::Failed | Reason::Expired => (
                        t(strings.t("The phone could not be connected")),
                        t(strings.t("Check that the phone and this computer are on the same network, then go on with a new code.")),
                    ),
                };
                Page {
                    title,
                    lead: Some(lead),
                    wrong: false,
                    phone: None,
                    steps: Vec::new(),
                    note: None,
                    figure: Figure::Devices(Bond::None),
                    way_out: back,
                    erase,
                    actions: if *reason == Reason::Different { Vec::new() } else { vec![new_code] },
                }
            }
        }
    }

    /// Every page there is, for the size of the card: it is the same on all steps, so that nothing moves from one to the next and
    /// the way out stays where it was. A phone's name takes one line, whatever it is.
    pub fn all(strings: &Strings) -> Vec<Page> {
        let phone = Phone { name: "–".into(), model: "–".into() };
        let code = |expired| Step::Code { invitation: String::new(), expired };
        let digits = |again| Step::Digits { phone: phone.clone(), again };
        let ends = [Reason::Different, Reason::Expired, Reason::Left, Reason::Failed].map(Step::Ended);
        let steps =
            [Step::Intro, code(false), code(true), Step::Cable { code: true }, digits(false), digits(true), Step::Paired(phone)].into_iter().chain(ends);
        steps.map(|step| Page::of(&step, strings)).collect()
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;

    use super::*;

    #[test]
    fn each_step_has_the_buttons_that_mean_something_there() {
        let strings = Strings::new(Locale::Ko);
        let phone = || Phone { name: "내 휴대폰".into(), model: String::new() };
        let presses = |step: Step| {
            let page = Page::of(&step, &strings);
            let renew = if let Figure::Code { renew } = page.figure { renew.map(|(_, action)| action.press) } else { None };
            page.actions.iter().map(|action| action.press).chain(renew).collect::<Vec<_>>()
        };
        assert_eq!(presses(Step::Intro), [Press::Start]);
        assert_eq!(presses(Step::Code { invitation: "a".into(), expired: false }), [Press::Cable]);
        assert_eq!(presses(Step::Code { invitation: "a".into(), expired: true }), [Press::NewCode]);
        assert_eq!(presses(Step::Cable { code: false }), []);
        assert_eq!(presses(Step::Cable { code: true }), [Press::NewCode]);
        assert_eq!(presses(Step::Digits { phone: phone(), again: true }), [Press::Connect]);
        assert_eq!(presses(Step::Paired(phone())), []);
        assert_eq!(presses(Step::Ended(Reason::Different)), []);
        for reason in [Reason::Expired, Reason::Left, Reason::Failed] {
            assert_eq!(presses(Step::Ended(reason)), [Press::NewCode], "{reason:?}");
        }
    }
}
