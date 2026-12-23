//! The shortcuts of the workbench, in one table, and the rule for the keys of a terminal.
//!
//! **A terminal with the focus keeps its keys.** Whatever is pressed there belongs to the program in it, so Ctrl+W deletes a word and Tab
//! completes one. Coy has only Ctrl+Shift with anything, Ctrl+Tab, Ctrl+` and the size of the text, which no program hears from other
//! terminals either ([`stays_coys`]). The rule holds by itself: an entry says whether it holds in a terminal, a test compares that with
//! the rule, and [`bind`] frees every other key there, those of the Kit among them. The frame draws each terminal in the context
//! [`TERMINAL`], so its part has nothing to do for this and takes its keys with `on_key_down`.

use std::sync::OnceLock;

use gpui_kit::*;

use super::Side;

/// The key context of every document, and with it that of a terminal.
pub const DOCUMENT: &str = "Document";
pub const TERMINAL: &str = "Terminal";
/// That of a view in the side panel.
pub const SIDE_VIEW: &str = "SideView";

actions!(
    workbench,
    [
        /// To find in what has the focus: a file, a terminal, the conversation. Each answers it with `on_action`.
        Find
    ]
);

/// Where a shortcut holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Everywhere,
    NotInTerminal,
    InTerminal,
}

impl Holds {
    fn context(self) -> Option<&'static str> {
        match self {
            Holds::Everywhere => None,
            // As far out as it goes: what a field has bound itself, as an editor has Ctrl+F, comes first there.
            Holds::NotInTerminal => Some("Root && !Terminal"),
            Holds::InTerminal => Some(TERMINAL),
        }
    }
}

/// What a shortcut does.
#[derive(Clone, Copy)]
pub enum Does {
    /// The same wherever the focus is. It does nothing while a question is open.
    Run(fn(&mut Window, &mut App)),
    /// An action goes to whatever has the focus. [`asks`] makes it.
    Ask { action: fn() -> Box<dyn Action>, bind: fn(&'static str, Option<&str>) -> KeyBinding },
}

/// A shortcut that sends the action `A` to whatever has the focus.
pub const fn asks<A: Action + Default>() -> Does {
    Does::Ask { action: || Box::new(A::default()), bind: |keys, context| KeyBinding::new(keys, A::default(), context) }
}

pub struct Shortcut {
    /// What it is called in a list, as a key of the catalogs. Two entries of one name are one shortcut that has other keys in a terminal.
    pub label: &'static str,
    /// The keys as GPUI writes them.
    pub keys: &'static str,
    pub holds: Holds,
    pub does: Does,
}

impl Shortcut {
    /// The keys as they stand on the keyboard: `Ctrl+Shift+E`.
    pub fn shown(&self) -> String {
        let mut keys = self.keys;
        let mut shown = String::new();
        while let Some((modifier, rest)) = keys.split_once('-').filter(|(_, rest)| !rest.is_empty()) {
            shown.push_str(match modifier {
                "ctrl" => "Ctrl+",
                "shift" => "Shift+",
                "alt" => "Alt+",
                other => unreachable!("{other} is on no keyboard that Coy runs with"),
            });
            keys = rest;
        }
        let mut key = keys.chars();
        shown.extend(key.next().map(|first| first.to_ascii_uppercase()).into_iter().chain(key));
        shown
    }

    pub fn run(&self, window: &mut Window, cx: &mut App) {
        match self.does {
            Does::Run(run) => run(window, cx),
            Does::Ask { action, .. } => window.dispatch_action(action(), cx),
        }
    }
}

pub const TABLE: &[Shortcut] = &[
    Shortcut { label: "Go to File…", keys: "ctrl-p", holds: Holds::NotInTerminal, does: Does::Run(crate::quick_open::open) },
    Shortcut { label: crate::quick_open::COMMANDS, keys: "ctrl-shift-p", holds: Holds::Everywhere, does: Does::Run(crate::quick_open::open_commands) },
    Shortcut { label: "Show files", keys: "ctrl-shift-e", holds: Holds::Everywhere, does: Does::Run(|window, cx| super::show_side(Side::Files, window, cx)) },
    Shortcut {
        label: "Search files",
        keys: "ctrl-shift-f",
        holds: Holds::NotInTerminal,
        does: Does::Run(|window, cx| super::show_side(Side::Search, window, cx)),
    },
    Shortcut {
        label: "Show changes",
        keys: "ctrl-shift-g",
        holds: Holds::Everywhere,
        does: Does::Run(|window, cx| super::show_side(Side::Changes, window, cx)),
    },
    Shortcut { label: "Show the terminal", keys: "ctrl-`", holds: Holds::Everywhere, does: Does::Run(super::show_terminal) },
    Shortcut { label: "Hide or show the work pane", keys: "ctrl-\\", holds: Holds::NotInTerminal, does: Does::Run(super::toggle_pane) },
    Shortcut { label: "Widen the work pane", keys: "ctrl-shift-m", holds: Holds::Everywhere, does: Does::Run(super::widen_pane) },
    Shortcut { label: "Close tab", keys: "ctrl-w", holds: Holds::NotInTerminal, does: Does::Run(super::close_document) },
    Shortcut { label: "Close tab", keys: "ctrl-shift-w", holds: Holds::InTerminal, does: Does::Run(super::close_document) },
    Shortcut { label: "Next tab", keys: "ctrl-tab", holds: Holds::Everywhere, does: Does::Run(|window, cx| super::step_document(1, window, cx)) },
    Shortcut { label: "Previous tab", keys: "ctrl-shift-tab", holds: Holds::Everywhere, does: Does::Run(|window, cx| super::step_document(-1, window, cx)) },
    Shortcut { label: "Find", keys: "ctrl-f", holds: Holds::NotInTerminal, does: asks::<Find>() },
    Shortcut { label: "Go to line", keys: "ctrl-g", holds: Holds::NotInTerminal, does: asks::<super::file::GoToLine>() },
    Shortcut { label: "Save file", keys: "ctrl-s", holds: Holds::NotInTerminal, does: asks::<super::file::Save>() },
    Shortcut { label: "Find", keys: "ctrl-shift-f", holds: Holds::InTerminal, does: asks::<Find>() },
    Shortcut { label: "Copy", keys: "ctrl-shift-c", holds: Holds::InTerminal, does: asks::<super::terminal::Copy>() },
    Shortcut { label: "Paste", keys: "ctrl-shift-v", holds: Holds::InTerminal, does: asks::<super::terminal::Paste>() },
    Shortcut { label: "Next change", keys: "f7", holds: Holds::NotInTerminal, does: asks::<super::diff::NextChange>() },
    Shortcut { label: "Previous change", keys: "shift-f7", holds: Holds::NotInTerminal, does: asks::<super::diff::PreviousChange>() },
];

/// The keys of the shortcut with this label where the focus is not in a terminal, for a tooltip or a menu.
pub fn shown(label: &str) -> Option<String> {
    TABLE.iter().find(|shortcut| shortcut.label == label && shortcut.holds != Holds::InTerminal).map(Shortcut::shown)
}

/// Whether Coy takes this in a terminal too.
fn stays_coys(keys: &Keystroke) -> bool {
    let Modifiers { control, shift, alt, platform, .. } = keys.modifiers;
    let size_of_text = ["=", "+", "-", "0"].contains(&keys.key.as_str());
    control && !alt && !platform && (shift || size_of_text || ["tab", "`"].contains(&keys.key.as_str()))
}

/// What frees, in a terminal, the keys that others have bound.
fn freed<'a>(bound: impl IntoIterator<Item = &'a KeyBinding>) -> Vec<KeyBinding> {
    let mut freed: Vec<KeyBinding> = Vec::new();
    for binding in bound {
        // One of several strokes would hold back the first of them.
        let Some(first) = binding.keystrokes().first() else { continue };
        let keys = written(first.inner());
        if !stays_coys(first.inner()) && !freed.iter().any(|known| written(known.keystrokes()[0].inner()) == keys) {
            freed.push(KeyBinding::new(leaked(keys), NoAction, Some(TERMINAL)));
        }
    }
    freed
}

/// The keys as GPUI reads them.
fn written(keys: &Keystroke) -> String {
    let Modifiers { control, alt, shift, platform, function } = keys.modifiers;
    let modifiers = [(control, "ctrl-"), (alt, "alt-"), (shift, "shift-"), (platform, "super-"), (function, "fn-")];
    modifiers.into_iter().filter(|(held, _)| *held).map(|(_, name)| name).chain([keys.key.as_str()]).collect()
}

/// GPUI takes the keys of a binding for the life of the program, and there are as many as there are keys that somebody binds.
fn leaked(keys: String) -> &'static str {
    Box::leak(keys.into_boxed_str())
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = workbench, no_json)]
struct Pressed(usize);

/// The bindings of the table.
fn bindings() -> Vec<KeyBinding> {
    let table = TABLE.iter().enumerate();
    let bind = |(at, shortcut): (usize, &Shortcut)| match shortcut.does {
        Does::Run(_) => KeyBinding::new(shortcut.keys, Pressed(at), shortcut.holds.context()),
        Does::Ask { bind, .. } => bind(shortcut.keys, shortcut.holds.context()),
    };
    table.map(bind).collect()
}

/// Binds the shortcuts, after everything else has bound its own.
pub fn bind(cx: &mut App) {
    static BOUND: OnceLock<()> = OnceLock::new();
    if BOUND.set(()).is_err() {
        return;
    }
    let freed = freed(cx.key_bindings().borrow().bindings());
    cx.bind_keys(freed);
    cx.bind_keys(bindings());
    cx.on_action(|pressed: &Pressed, cx| {
        let Pressed(at) = *pressed;
        // The window is in the middle of the key press.
        cx.defer(move |cx| {
            let Some(window) = cx.active_window() else { return };
            let _ = window.update(cx, |_, window, cx| {
                use gpui_kit::component::WindowExt;
                if !window.has_active_dialog(cx) {
                    TABLE[at].run(window, cx);
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own among the names that come with `super::*`.
    use std::prelude::v1::test;

    use super::*;

    fn stack(contexts: &[&str]) -> Vec<KeyContext> {
        contexts.iter().map(|context| KeyContext::parse(context).unwrap()).collect()
    }

    /// The label of what the keys do there.
    fn pressed(keymap: &Keymap, keys: &'static str, contexts: &[&str]) -> Option<&'static str> {
        let (found, _) = keymap.bindings_for_input(&[Keystroke::parse(keys).unwrap()], &stack(contexts));
        let action = found.first()?.action();
        Some(match action.as_any().downcast_ref::<Pressed>() {
            Some(Pressed(at)) => TABLE[*at].label,
            None if action.as_any().is::<Find>() => "Find",
            None => "another's",
        })
    }

    /// The Kit binds these, and the app the size of the text (fonts.rs).
    fn others() -> Vec<KeyBinding> {
        let bind = |keys, context| KeyBinding::new(keys, menu_like::Other, context);
        let root = ["tab", "shift-tab", "ctrl-c"].map(|keys| bind(keys, Some("Root")));
        let sizes = ["ctrl-=", "ctrl--", "ctrl-0"].map(|keys| bind(keys, None));
        let input = ["ctrl-f", "ctrl-h", "ctrl-a", "escape", "tab", "enter"].map(|keys| bind(keys, Some("Input")));
        root.into_iter().chain(sizes).chain(input).collect()
    }

    mod menu_like {
        gpui_kit::actions!(test, [Other]);
    }

    fn keymap() -> Keymap {
        let others = others();
        let freed = freed(&others);
        let mut keymap = Keymap::default();
        keymap.add_bindings(others);
        keymap.add_bindings(freed);
        keymap.add_bindings(bindings());
        keymap
    }

    const IN_TERMINAL: [&str; 3] = ["Root", DOCUMENT, "Document Terminal"];
    const IN_FILE: [&str; 3] = ["Root", DOCUMENT, "Input"];
    const IN_COMPOSER: [&str; 2] = ["Root", "Input"];

    #[test]
    fn a_shortcut_holds_in_a_terminal_only_by_the_rule() {
        for shortcut in TABLE {
            let coys = stays_coys(&Keystroke::parse(shortcut.keys).unwrap());
            assert_eq!(shortcut.holds != Holds::NotInTerminal || shortcut.keys == "ctrl-shift-f", coys, "{}", shortcut.keys);
            assert_ne!((shortcut.holds, coys), (Holds::Everywhere, false), "{}", shortcut.keys);
        }
    }

    #[test]
    fn a_terminal_keeps_its_keys() {
        let keymap = keymap();
        let theirs = ["ctrl-w", "ctrl-\\", "ctrl-p", "ctrl-f", "ctrl-c", "ctrl-a", "ctrl-h", "tab", "shift-tab", "escape", "enter", "alt-b", "ctrl-z"];
        for keys in theirs {
            assert_eq!(pressed(&keymap, keys, &IN_TERMINAL), None, "{keys} is the program's");
        }
        let coys = [
            ("ctrl-shift-e", "Show files"),
            ("ctrl-shift-g", "Show changes"),
            ("ctrl-shift-f", "Find"),
            ("ctrl-shift-w", "Close tab"),
            ("ctrl-`", "Show the terminal"),
            ("ctrl-tab", "Next tab"),
            ("ctrl-shift-tab", "Previous tab"),
            ("ctrl--", "another's"),
        ];
        for (keys, label) in coys {
            assert_eq!(pressed(&keymap, keys, &IN_TERMINAL), Some(label), "{keys}");
        }
        // A field in a terminal, such as the one to find with, is a field as any other.
        assert_eq!(pressed(&keymap, "ctrl-a", &["Root", "Document Terminal", "Input"]), Some("another's"));
    }

    #[test]
    fn elsewhere_the_table_holds_and_takes_nothing_from_a_field() {
        let keymap = keymap();
        for contexts in [&IN_FILE[..], &IN_COMPOSER[..], &["Root"][..]] {
            for (keys, label) in [("ctrl-w", "Close tab"), ("ctrl-shift-f", "Search files"), ("ctrl-\\", "Hide or show the work pane")] {
                assert_eq!(pressed(&keymap, keys, contexts), Some(label), "{keys} in {contexts:?}");
            }
        }
        for keys in ["ctrl-f", "ctrl-h", "escape", "tab"] {
            assert_eq!(pressed(&keymap, keys, &IN_FILE), Some("another's"), "{keys}: the editor's own comes first");
        }
        assert_eq!(pressed(&keymap, "ctrl-f", &["Root", "Conversation"]), Some("Find"));
        assert_eq!(pressed(&keymap, "ctrl-shift-w", &IN_FILE), None);
    }

    #[test]
    fn no_two_shortcuts_have_the_same_keys_in_one_place() {
        for (at, one) in TABLE.iter().enumerate() {
            for other in &TABLE[at + 1..] {
                let apart = matches!((one.holds, other.holds), (Holds::InTerminal, Holds::NotInTerminal) | (Holds::NotInTerminal, Holds::InTerminal));
                assert!(one.keys != other.keys || apart, "{} is there twice", one.keys);
            }
        }
    }

    #[test]
    fn the_keys_are_shown_as_they_stand_on_the_keyboard_and_the_labels_are_in_the_catalogs() {
        assert_eq!(shown("Show files").as_deref(), Some("Ctrl+Shift+E"));
        assert_eq!(shown("Show the terminal").as_deref(), Some("Ctrl+`"));
        assert_eq!(shown("Hide or show the work pane").as_deref(), Some("Ctrl+\\"));
        assert_eq!(shown("Next tab").as_deref(), Some("Ctrl+Tab"));
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let english: Vec<_> = TABLE.iter().map(|shortcut| shortcut.label).filter(|label| strings.t(label) == *label).collect();
        assert!(english.is_empty(), "{english:?}");
    }
}
