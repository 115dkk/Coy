//! The names of keys.

/// The name a page knows a key by (<https://www.w3.org/TR/uievents-key/>) for the one the desktop's toolkit gives it: `backspace` is `Backspace`,
/// `left` is `ArrowLeft`, `space` is a space. A character, and a name a page knows already, stay as they are.
pub fn name(key: &str) -> &str {
    match key {
        "alt" => "Alt",
        "back" => "BrowserBack",
        "backspace" => "Backspace",
        "capslock" => "CapsLock",
        "control" | "ctrl" => "Control",
        "copy" => "Copy",
        "cut" => "Cut",
        "delete" => "Delete",
        "down" => "ArrowDown",
        "end" => "End",
        "enter" => "Enter",
        "escape" => "Escape",
        "forward" => "BrowserForward",
        "home" => "Home",
        "insert" => "Insert",
        "left" => "ArrowLeft",
        "menu" => "ContextMenu",
        "new" => "New",
        "open" => "Open",
        "pagedown" => "PageDown",
        "pageup" => "PageUp",
        "paste" => "Paste",
        "platform" | "super" | "win" | "cmd" => "Meta",
        "right" => "ArrowRight",
        "save" => "Save",
        "shift" => "Shift",
        "space" => " ",
        "tab" => "Tab",
        "up" => "ArrowUp",
        _ => function(key).unwrap_or(key),
    }
}

/// `f1` to `f24`.
fn function(key: &str) -> Option<&'static str> {
    const KEYS: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23",
        "F24",
    ];
    let number = key.strip_prefix('f')?;
    KEYS.into_iter().find(|name| name.strip_prefix('F') == Some(number))
}

/// The bits of the frame channel's `modifiers`.
pub const CONTROL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const META: u8 = 8;

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn a_key_of_the_toolkit_gets_the_name_a_page_knows() {
        for (key, expected) in [
            ("enter", "Enter"),
            ("left", "ArrowLeft"),
            ("space", " "),
            ("f1", "F1"),
            ("f12", "F12"),
            ("f24", "F24"),
            ("f", "f"),
            ("f25", "f25"),
            ("f1x", "f1x"),
            ("a", "a"),
            ("A", "A"),
            ("한", "한"),
            ("Enter", "Enter"),
            ("ArrowLeft", "ArrowLeft"),
            ("", ""),
        ] {
            assert_eq!(name(key), expected, "{key}");
        }
    }
}
