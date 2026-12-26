//! Settings, Phone, other networks: the switch and how it stands, below the one that lets phones connect at all, and among the connection
//! details how the way is opened. Most people see the switch and one line.

use coy_i18n::{Arg, Strings};
use gpui_kit::component::input::{Input, NumberInput};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::state::{Fault, Kind, OUTSIDE_PORTS, Page, Standing, Way, closed, outside_port_of};
use super::{PhonePanel, ago, now_ms, port_width};
use crate::copy_button::{CopyButton, SIDE};
use crate::extensions::title;
use crate::fonts::CodeText;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

const WAYS: [(Kind, &str); 3] = [(Kind::Auto, "Automatic"), (Kind::Forward, "Port forwarding"), (Kind::Fixed, "Fixed address")];

/// What an address looks like, in the empty field and where one is wrong.
pub(super) const EXAMPLE: &str = "home.iptime.org:22690";

/// A phone hears of the address only while it is connected, so one that was elsewhere when this was turned on has to come home once.
const NONE_YET: &str = "No phone has connected from another network yet. First open Coy on the phone in the same Wi-Fi, so that it learns this address. \
    Then turn off Wi-Fi and open Coy again.";

/// As long as an address of IPv4 gets. It keeps the place of the one that is not known yet.
const LONGEST: &str = "255.255.255.255:65535";

/// Which of the fields has something else than the way that holds.
#[derive(Clone, Copy, Default)]
pub(super) struct Typed {
    port: bool,
    address: bool,
}

/// What is wrong with an address. The names in it are filled by [`PhonePanel::below_address`].
fn says(fault: Fault) -> &'static str {
    match fault {
        Fault::Form => "Enter an address or a name with the outside port, as in {{example}}.",
        Fault::NoPort => "Add the outside port at the end, as in {{example}}.",
        Fault::Port => "The outside port has to be a number from {{least}} to {{most}}.",
        Fault::Home => "This address cannot be reached from the Internet, so enter the router's public address.",
    }
}

/// When a phone last came in from another network, in the largest unit alone.
fn last_came(at: u64, now: u64, strings: &Strings) -> String {
    match ago(at, now, strings) {
        Some(time) => strings.t_with("Last connected from another network {{time}} ago", &[("time", Arg::Str(&time))]),
        None => strings.t("Last connected from another network just now").into_owned(),
    }
}

impl PhonePanel {
    // ── the switch, and how it stands ──

    /// Nothing while no phone could use it, or where the core does not know of it.
    pub(super) fn outside(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.page.offers_outside() {
            return None;
        }
        let name = t(cx, "Connect from other networks");
        let help = t(cx, "Paired phones can also connect over mobile data or another Wi-Fi network. Coy opens a port to the Internet for this.");
        let switch = Switch::new("connect-from-outside")
            .checked(self.page.outside_on())
            .disabled(self.core.is_none())
            .accessibility_label(name.clone())
            // Two presses can come before the page is drawn again, so it is the page that knows what the second one turns.
            .on_click(cx.listener(|this, _: &bool, window, cx| this.change(window, cx, Page::turn_outside)));
        let stands = self.page.standing().map(|standing| div().w_full().pb(px(14.)).child(self.stands(standing, app, cx)));
        Some(v_flex().w_full().child(widgets::setting(name, Some(help), switch, true, app)).children(stands).into_any_element())
    }

    fn stands(&self, standing: Standing<'_>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let fixed = match self.page.way() {
            Some(Way::Fixed(address)) => Some(address),
            _ => None,
        };
        let (address, waits) = match standing {
            Standing::Closed(reason) => return self.notice(&closed(reason), app, cx),
            Standing::Open(address) => (address.to_owned(), None),
            Standing::Opening { router: true } => (LONGEST.to_owned(), Some("Asking the router to open a port…")),
            Standing::Opening { router: false } => (fixed.unwrap_or_else(|| LONGEST.to_owned()), Some("Looking up the public address…")),
        };
        // While the address is not known, its line is laid out with one that is not painted. So nothing moves when it comes, however the
        // window and the text are sized. An address of IPv4 asks for the room of the longest one, or a short one could do with a line less.
        let copied = address.clone();
        let copy = match waits {
            Some(_) => div().size(SIDE).into_any_element(),
            None => CopyButton::new("copy-outside-address", t(cx, "Copy address"), move |_| Some(copied.clone())).says_nothing().into_any_element(),
        };
        let words = |text: SharedString| div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft).child(text);
        let code = |text: String| div().code_font(cx).text_size(app.font_code).line_height(app.line_ui).text_color(app.text).child(SharedString::from(text));
        let room = code(LONGEST.to_owned()).h_0().overflow_hidden().invisible().whitespace_nowrap().pr(SIDE + px(4.));
        let shown = h_flex().max_w_full().gap(px(4.)).child(code(address).min_w_0()).child(div().flex_none().child(copy));
        let line = h_flex()
            .w_full()
            .min_h(SIDE)
            .flex_wrap()
            .gap_x(px(8.))
            .child(words(t(cx, "Address from outside")))
            .child(v_flex().min_w_0().max_w_full().items_start().child(shown).child(room))
            .when(waits.is_some(), |line| line.invisible());
        let waiting = waits.map(|waits| {
            let line = SIDE.max(app.line_ui);
            let mark = h_flex().h(line).flex_none().child(WorkingMark::new(app.status_running).with_size(Size::Size(px(14.))));
            let words = words(t(cx, waits)).min_w_0().pt((line - app.line_ui) / 2.);
            h_flex().absolute().top_0().left_0().w_full().items_start().gap(px(8.)).child(mark).child(words)
        });
        let came = match self.page.last_came_at() {
            Some(at) => widgets::muted(last_came(at, now_ms(), &cx.global::<I18n>().0), app),
            // Nobody is asked to try what is not open yet.
            None => widgets::muted(t(cx, NONE_YET), app).when(waits.is_some(), |hint| hint.invisible()),
        };
        v_flex().w_full().gap(px(2.)).child(div().relative().w_full().child(line).children(waiting)).child(came).into_any_element()
    }

    // ── how the way is opened ──

    pub(super) fn typed(&self, cx: &App) -> Typed {
        let (port, address) = (self.outside_port.read(cx).value(), self.address.read(cx).value());
        match self.page.way() {
            Some(Way::Forward(held)) => Typed { port: outside_port_of(&port) != Some(held), address: false },
            Some(Way::Fixed(held)) => Typed { port: false, address: address.trim() != held },
            _ => Typed::default(),
        }
    }

    /// Puts what holds into its field, unless the person is typing there.
    pub(super) fn show_way(&mut self, typed: Typed, window: &mut Window, cx: &mut Context<Self>) {
        let (field, held) = match self.page.way() {
            _ if self.page.is_entering() => return,
            Some(Way::Forward(port)) if !typed.port => (&self.outside_port, port.to_string()),
            Some(Way::Fixed(address)) if !typed.address => (&self.address, address),
            _ => return,
        };
        field.update(cx, |field, cx| {
            if field.value() != held.as_str() {
                field.set_value(held, window, cx);
            }
        });
    }

    fn choose(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let (port, address) = (self.outside_port.read(cx).value(), self.address.read(cx).value());
        self.change(window, cx, |page| page.choose(kind, &port, &address));
        if self.page.is_entering() {
            self.address.update(cx, |address, cx| address.focus(window, cx));
        }
    }

    /// Sends what stands in the field of the choice that is on. It is asked for: each beginning of a port is a port too, and the phones would
    /// be told of every one.
    pub(super) fn apply_way(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.is_none() {
            return;
        }
        match self.page.kind() {
            Some(Kind::Forward) => {
                let Some(port) = outside_port_of(&self.outside_port.read(cx).value()) else { return };
                self.change(window, cx, |page| page.go_by(Way::Forward(port)));
            }
            Some(Kind::Fixed) => {
                let address = self.address.read(cx).value();
                self.change(window, cx, |page| page.enter_address(&address));
            }
            Some(Kind::Auto) | None => return,
        }
        // As it was sent, without the spaces around it.
        if self.page.fault().is_none() {
            self.show_way(Typed::default(), window, cx);
        }
    }

    pub(super) fn way_row(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.page.offers_outside() {
            return None;
        }
        let (ready, chosen) = (self.core.is_some(), self.page.kind());
        let mut buttons = h_flex().max_w_full().flex_wrap().gap(px(6.));
        for (at, (kind, words)) in WAYS.into_iter().enumerate() {
            let on = Some(kind) == chosen;
            let button = widgets::button(("outside-way", at), t(cx, words), if on { Look::Primary } else { Look::Plain }, ready, app);
            buttons = buttons.child(button.when(ready && !on, |button| button.on_click(cx.listener(move |this, _, window, cx| this.choose(kind, window, cx)))));
        }
        // The buttons are on the line of the name: below what they do, they would move from under the pointer with each choice.
        let name = h_flex().w_full().flex_wrap().justify_between().gap_x(px(24.)).gap_y(px(8.)).child(title(t(cx, "Outside connection"), app)).child(buttons);
        let port = self.page.port().unwrap_or_default().to_string();
        let about = chosen.map(|kind| match kind {
            Kind::Auto => t(cx, "Coy asks the router."),
            Kind::Forward => t_with(
                cx,
                "You have set up port forwarding on the router. Forward the outside port to port {{port}} of this computer.",
                &[("port", Arg::Str(&port))],
            ),
            Kind::Fixed => t(cx, "An address or name that leads to your router, with the outside port."),
        });
        let field = match chosen {
            Some(Kind::Forward) => Some(self.port_field(ready, app, cx)),
            Some(Kind::Fixed) => Some(self.address_field(ready, app, cx)),
            Some(Kind::Auto) | None => None,
        };
        let head = v_flex().w_full().gap(px(4.)).child(name).children(about.map(|about| widgets::muted(about, app)));
        let row = v_flex().w_full().py(px(14.)).gap(px(10.)).border_b_1().border_color(app.border_muted);
        Some(row.child(head).children(field).into_any_element())
    }

    fn apply_button(&self, ready: bool, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        widgets::button("apply-outside-way", t(cx, "Apply"), if ready { Look::Primary } else { Look::Plain }, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.apply_way(window, cx))))
    }

    fn port_field(&self, ready: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let good = outside_port_of(&self.outside_port.read(cx).value()).is_some();
        let label = t(cx, "Outside port");
        let field = NumberInput::new(&self.outside_port).small().h(px(28.)).disabled(!ready).accessibility_label(label.clone());
        let apply = self.apply_button(ready && good && self.typed(cx).port, app, cx);
        let (least, most) = (OUTSIDE_PORTS.start().to_string(), OUTSIDE_PORTS.end().to_string());
        let range = t_with(cx, "A number from {{least}} to {{most}}.", &[("least", Arg::Str(&least)), ("most", Arg::Str(&most))]);
        let range = widgets::muted(range, app).when(!good, |range| range.text_color(app.danger));
        let enter = h_flex().gap(px(8.)).child(h_flex().flex_none().w(port_width(app)).child(field)).child(apply);
        let line = h_flex().w_full().flex_wrap().gap_x(px(12.)).gap_y(px(6.)).child(title(label, app)).child(enter);
        v_flex().w_full().gap(px(6.)).child(line).child(range)
    }

    fn address_field(&self, ready: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let entering = self.page.is_entering();
        let field = Input::new(&self.address).disabled(!ready).appearance(false).bordered(false).text_size(app.font_ui);
        let field = field.aria_label(t(cx, "Fixed address"));
        // Where the example does not fit beside the button, the button goes below.
        // The Kit's field grows with the text and the plate does not, so it is held by its middle.
        let plate =
            h_flex().flex_1().min_w(app.font_ui * 13.).h(px(32.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(field);
        let apply = self.apply_button(ready && (entering || self.typed(cx).address), app, cx);
        v_flex().w_full().gap(px(6.)).child(h_flex().w_full().flex_wrap().gap(px(8.)).child(plate).child(apply)).children(self.below_address(app, cx))
    }

    /// What is wrong with the address, or that there is none yet.
    fn below_address(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let Some(fault) = self.page.fault() else {
            return self.page.is_entering().then(|| widgets::muted(t(cx, "This holds once you have entered an address."), app));
        };
        let (least, most) = (OUTSIDE_PORTS.start().to_string(), OUTSIDE_PORTS.end().to_string());
        let args = [("example", Arg::Str(EXAMPLE)), ("least", Arg::Str(&least)), ("most", Arg::Str(&most))];
        Some(widgets::muted(t_with(cx, says(fault), &args), app).text_color(app.danger))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::reach::ReachOutsideReason;

    use super::{Fault, NONE_YET, WAYS, last_came, says};
    use crate::phone_settings::state::closed;
    use crate::strings::tests::untranslated;

    const REASONS: [ReachOutsideReason; 5] = [
        ReachOutsideReason::NoRouter,
        ReachOutsideReason::Refused,
        ReachOutsideReason::BehindAnother,
        ReachOutsideReason::NoNetwork,
        ReachOutsideReason::PublicAddressUnavailable,
    ];

    #[test]
    fn a_phone_from_outside_says_when_it_was_there_in_one_unit() {
        let (now, en, ko) = (1_790_000_000_000, Strings::new(Locale::En), Strings::new(Locale::Ko));
        assert_eq!(last_came(now - 59_000, now, &en), "Last connected from another network just now");
        assert_eq!(last_came(now + 5_000, now, &en), "Last connected from another network just now", "the page may be older");
        assert_eq!(last_came(now - 3 * 3_600_000 - 59 * 60_000, now, &en), "Last connected from another network 3h ago");
        assert_eq!(last_came(now - 3 * 86_400_000, now, &ko), "다른 네트워크에서 마지막으로 연결: 3일 전");
    }

    /// The keys that are not in place, for which the test over the sources does not look.
    #[test]
    fn every_word_is_in_the_catalogs() {
        let waits = ["Asking the router to open a port…", "Looking up the public address…"];
        let faults = [Fault::Form, Fault::NoPort, Fault::Port, Fault::Home].map(says);
        let keys = WAYS.iter().map(|(_, words)| *words).chain([NONE_YET]).chain(waits).chain(faults).chain(REASONS.map(|reason| closed(reason).text));
        assert_eq!(untranslated(keys), Vec::<String>::new());
    }

    /// What to choose is named by what is written on it.
    #[test]
    fn a_way_that_is_shut_names_the_choice_that_helps() {
        let names = |reason: ReachOutsideReason| match reason {
            ReachOutsideReason::NoRouter | ReachOutsideReason::Refused | ReachOutsideReason::BehindAnother => Some("Port forwarding"),
            ReachOutsideReason::PublicAddressUnavailable => Some("Fixed address"),
            ReachOutsideReason::NoNetwork => None,
        };
        for strings in Locale::ALL.map(Strings::new) {
            for (reason, choice) in REASONS.into_iter().filter_map(|reason| Some((reason, names(reason)?))) {
                assert!(strings.t(closed(reason).text).contains(&*strings.t(choice)), "{:?}: {reason:?}", strings.locale());
            }
        }
    }
}
