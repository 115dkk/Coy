//! The menu of the right button in a page.
//!
//! The engine says that there is to be a menu and what lies under the pointer: a page may have a menu of its own, and then there is none of
//! Coy's. What the menu does is Coy's too, but for what changes or reads the text of the page. A paste goes the way of every paste, and what is
//! copied comes back as everything that a page copies.

use coy_page_link::{Edit, Menu, Side, ToEngine, side};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use url::Url;

use super::leads::{engine_of, web_is_open};
use super::{PageDocument, start};
use crate::strings::t;

/// The room that is left free around a menu.
const FREE: f32 = 8.;

/// A menu that is open.
pub(super) struct Offer {
    id: u64,
    /// Where the button was pressed, from the page's corner on.
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    /// The menu's. It cannot be asked for them while one of its lines acts.
    keys: FocusHandle,
    _gone: [Subscription; 2],
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Opens an address in a tab of its own.
    Open(Url),
    /// Opens it in the person's browser.
    Browse(Url),
    CopyAddress(String),
    Edit(Edit),
    Paste,
    Back,
    Forward,
    Reload,
}

struct Item {
    label: &'static str,
    act: Act,
    enabled: bool,
}

/// What fits the place, in groups. What could do nothing there is left out; where text is written the four have their places, and what does
/// nothing at the moment is faint. `open`: whether the web opens in a tab. The person is signed in in their browser, so that stays beside it.
fn items(menu: &Menu, back: bool, forward: bool, open: bool) -> Vec<Vec<Item>> {
    let item = |label, act| Item { label, act, enabled: true };
    let edit = |label, edit| Item { label, act: Act::Edit(edit), enabled: menu.edits.contains(&edit) };
    // Such an address leads nowhere from outside of the page.
    let leads = |address: &&String| !["javascript:", "blob:"].iter().any(|scheme| address.starts_with(scheme));
    let link = menu.link.iter().filter(leads).flat_map(|link| {
        let url = Url::parse(link).ok();
        let tab = url.clone().filter(|url| engine_of(url, open).is_some()).map(|url| item("Open in a new page", Act::Open(url)));
        let browser = url.filter(|url| matches!(side(url), Side::Web | Side::Browser)).map(|url| item("Open in browser", Act::Browse(url)));
        tab.into_iter().chain(browser).chain([item("Copy link", Act::CopyAddress(link.clone()))])
    });
    let picture = menu.picture.iter().filter(leads).map(|picture| item("Copy image address", Act::CopyAddress(picture.clone())));
    let mut groups = vec![link.collect::<Vec<_>>(), picture.collect()];
    let about_it = groups.iter().any(|group| !group.is_empty());
    let mut text = vec![edit("Cut", Edit::Cut), edit("Copy", Edit::Copy), item("Paste", Act::Paste), edit("Select all", Edit::SelectAll)];
    if !menu.writes {
        text.retain(|item| item.enabled && item.act != Act::Paste);
        let selected = menu.edits.contains(&Edit::Copy);
        if about_it && !selected {
            text.clear();
        } else if !about_it && !selected {
            groups.push(vec![
                Item { enabled: back, ..item("Back", Act::Back) },
                Item { enabled: forward, ..item("Forward", Act::Forward) },
                item("Reload", Act::Reload),
            ]);
        }
    }
    groups.push(text);
    groups.retain(|group| !group.is_empty());
    groups
}

impl PageDocument {
    pub(super) fn open_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_open(window, cx);
        if !self.is_theirs(window) {
            return self.say(ToEngine::Leave { id: menu.id });
        }
        let (this, focus) = (cx.weak_entity(), self.focus.clone());
        let groups = items(&menu, self.can_travel(true), self.can_travel(false), web_is_open());
        let shown = PopupMenu::build(window, cx, |mut shown, _, cx| {
            shown = shown.action_context(focus);
            for (at, group) in groups.into_iter().enumerate() {
                if at > 0 {
                    shown = shown.separator();
                }
                for Item { label, act, enabled } in group {
                    let this = this.clone();
                    let does = move |_: &ClickEvent, window: &mut Window, cx: &mut App| drop(this.update(cx, |this, cx| this.act(act.clone(), window, cx)));
                    shown = shown.item(PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(does));
                }
            }
            shown
        });
        let (at, keys) = (point(px(menu.x), px(menu.y)), shown.focus_handle(cx));
        let _gone = [
            // It closes by itself, on Escape, a press beside it and once something was taken.
            cx.subscribe_in(&shown, window, |this, _, _: &DismissEvent, window, cx| this.leave_menu(window, cx)),
            // But the press into the field of the address is one that it does not hear of.
            cx.on_blur(&keys, window, Self::tell_keys),
        ];
        keys.focus(window, cx);
        self.offer = Some(Offer { id: menu.id, at, menu: shown, keys, _gone });
        cx.notify();
    }

    /// Whether the keys are the menu's. To the page they are its own meanwhile, as in a browser.
    pub(super) fn menu_has_keys(&self, window: &Window) -> bool {
        self.offer.as_ref().is_some_and(|offer| offer.keys.is_focused(window))
    }

    pub(super) fn leave_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.close_menu(None, window, cx) {
            self.say(ToEngine::Leave { id });
        }
        // The press that closed it may have given the keys to something else, and nobody has lost them for the page to hear of.
        self.tell_keys(window, cx);
    }

    /// Takes the menu away, if it is this one.
    pub(super) fn close_menu(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) -> Option<u64> {
        let had_keys = self.menu_has_keys(window);
        let offer = self.offer.take_if(|offer| id.is_none_or(|id| offer.id == id))?;
        if had_keys {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
        Some(offer.id)
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.close_menu(None, window, cx) else { return };
        self.hand.acts();
        if let Act::Edit(edit) = act {
            return self.say(ToEngine::Edit { id, edit });
        }
        self.say(ToEngine::Leave { id });
        match act {
            Act::Open(url) => start(&self.folder, Some(url), window, cx),
            Act::Browse(url) => cx.open_url(url.as_str()),
            Act::CopyAddress(address) => cx.write_to_clipboard(ClipboardItem::new_string(address)),
            Act::Paste => self.paste_in(cx.read_from_clipboard()),
            Act::Back => self.travel(true, window, cx),
            Act::Forward => self.travel(false, window, cx),
            Act::Reload => self.load(window, cx),
            Act::Edit(_) => {}
        }
    }

    /// The menu, over everything in the window: its words are Coy's.
    pub(super) fn menu(&self) -> Option<AnyElement> {
        let offer = self.offer.as_ref()?;
        let menu = anchored().position(self.origin + offer.at).snap_to_window_with_margin(px(FREE)).child(offer.menu.clone());
        Some(deferred(menu).with_priority(1).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn labels(menu: &Menu, open: bool) -> Vec<Vec<String>> {
        let label = |item: Item| if item.enabled { item.label.to_owned() } else { format!("({})", item.label) };
        items(menu, true, false, open).into_iter().map(|group| group.into_iter().map(label).collect()).collect()
    }

    #[test]
    fn a_menu_has_what_fits_the_place() {
        let edits = |edits: &[Edit]| Menu { edits: edits.to_vec(), ..Menu::default() };
        let link = |link: &str| Menu { link: Some(link.into()), ..edits(&[Edit::SelectAll]) };
        for (menu, expected) in [
            (edits(&[]), vec![vec!["Back", "(Forward)", "Reload"]]),
            (edits(&[Edit::SelectAll]), vec![vec!["Back", "(Forward)", "Reload"], vec!["Select all"]]),
            (edits(&[Edit::Copy, Edit::SelectAll]), vec![vec!["Copy", "Select all"]]),
            (Menu { writes: true, ..edits(&[]) }, vec![vec!["(Cut)", "(Copy)", "Paste", "(Select all)"]]),
            (Menu { writes: true, ..edits(&[Edit::Cut, Edit::Copy, Edit::SelectAll]) }, vec![vec!["Cut", "Copy", "Paste", "Select all"]]),
            (link("http://localhost:3000/a"), vec![vec!["Open in a new page", "Copy link"]]),
            (link("https://example.com/"), vec![vec!["Open in browser", "Copy link"]]),
            (link("mailto:a@example.com"), vec![vec!["Copy link"]]),
            // Nothing can be done with it, so it is a place like any other.
            (link("javascript:void 0"), vec![vec!["Back", "(Forward)", "Reload"], vec!["Select all"]]),
            (
                Menu { picture: Some("http://localhost/a.png".into()), ..link("http://localhost/") },
                vec![vec!["Open in a new page", "Copy link"], vec!["Copy image address"]],
            ),
            (Menu { edits: vec![Edit::Copy], ..link("http://localhost/") }, vec![vec!["Open in a new page", "Copy link"], vec!["Copy"]]),
            (Menu { picture: Some("blob:http://localhost/1".into()), ..edits(&[]) }, vec![vec!["Back", "(Forward)", "Reload"]]),
        ] {
            assert_eq!(labels(&menu, false), expected, "{menu:?}");
        }
    }

    #[test]
    fn a_link_to_the_web_opens_in_a_tab_too_once_the_web_is_open() {
        let link = |link: &str| labels(&Menu { link: Some(link.into()), ..Menu::default() }, true).remove(0);
        assert_eq!(link("https://example.com/"), ["Open in a new page", "Open in browser", "Copy link"]);
        assert_eq!(link("http://localhost:3000/"), ["Open in a new page", "Copy link"]);
        assert_eq!(link("http://192.168.0.1/"), ["Open in browser", "Copy link"]);
    }
}
