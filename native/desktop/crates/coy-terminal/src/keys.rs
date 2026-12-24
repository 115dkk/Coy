//! Keys as the bytes that a program in a terminal reads: those of xterm, and the Kitty keyboard protocol where the program asked for it.

use crate::Mode;

/// A key as the window names it. `name` is what the key is called without Shift where it is a letter (`a`, `enter`, `f5`, `pageup`,
/// `space`, `[`), and the sign itself where Shift makes another (`@`, `{`): then `shift` is false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key<'a> {
    pub name: &'a str,
    /// What it would type.
    pub text: Option<&'a str>,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    /// The Windows key or the like.
    pub logo: bool,
    pub press: Press,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    Down,
    /// It is held and comes again.
    Again,
    Up,
}

/// What goes to the program. `None` for a key that types text and nothing else: that comes by way of the input method, and the caller
/// leaves the key alone. An empty answer means that the key is the terminal's and there is nothing to send.
pub fn bytes(key: &Key, mode: Mode) -> Option<Vec<u8>> {
    let all = mode.contains(Mode::REPORT_ALL_KEYS_AS_ESC);
    let disambiguate = all || mode.contains(Mode::DISAMBIGUATE_ESC_CODES);
    let events = mode.contains(Mode::REPORT_EVENT_TYPES);
    let mut modifiers = 1 + key.shift as u8 + 2 * key.alt as u8 + 4 * key.control as u8 + 8 * key.logo as u8;
    if key.logo && !disambiguate {
        return None;
    }
    let event = match key.press {
        Press::Again if events => ":2",
        Press::Up if events => ":3",
        _ => "",
    };
    let character = if key.name == "space" { Some(' ') } else { single(key.name) };
    let control = match key.name {
        "enter" => Some(13),
        "tab" => Some(9),
        "backspace" => Some(127),
        "escape" => Some(27),
        _ => None,
    };
    let functional = function(key.name, disambiguate, all, &mut modifiers);
    if character.is_some() && !all && !key.control && !key.alt && !key.logo {
        return None;
    }
    if character.is_none() && control.is_none() && functional.is_none() {
        return None;
    }
    let reset_key = matches!(key.name, "enter" | "tab" | "backspace");
    if key.press == Press::Up && (!events || reset_key && !all) {
        return Some(Vec::new());
    }
    if let Some((number, end)) = functional {
        if modifiers == 1 && event.is_empty() && !disambiguate && number == 1 && (mode.contains(Mode::APP_CURSOR) || matches!(end, 'P'..='S')) {
            return Some(vec![27, b'O', end as u8]);
        }
        let number = if number == 1 && modifiers == 1 && event.is_empty() { String::new() } else { number.to_string() };
        return Some(sequence(number, end, modifiers, event, None));
    }
    let code = character.map(u32::from).or(control)?;
    if (disambiguate && (all || !reset_key || modifiers != 1)) || (!event.is_empty() && !reset_key) {
        let mut number = code.to_string();
        if key.shift
            && mode.contains(Mode::REPORT_ALTERNATE_KEYS)
            && let Some(shifted) = key.text.and_then(single)
            && shifted as u32 != code
            && !shifted.is_control()
        {
            number.push(':');
            number.push_str(&(shifted as u32).to_string());
        }
        let associated = if all && mode.contains(Mode::REPORT_ASSOCIATED_TEXT) && key.press != Press::Up { key.text.and_then(codepoints) } else { None };
        return Some(sequence(number, 'u', modifiers, event, associated));
    }
    let mut out = Vec::new();
    if key.alt {
        out.push(27);
    }
    match key.name {
        "tab" if key.shift => out.extend_from_slice(b"\x1b[Z"),
        "backspace" if key.control => out.push(8),
        _ if control.is_some() => out.push(code as u8),
        _ => {
            let c = character?;
            let c = if key.control { ctrl(c) } else { key.text.and_then(single).unwrap_or_else(|| if key.shift { c.to_ascii_uppercase() } else { c }) };
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    Some(out)
}

/// What typed text becomes for the program, once the input method has finished it.
pub fn text(text: &str, mode: Mode) -> Vec<u8> {
    if mode.contains(Mode::REPORT_ALL_KEYS_AS_ESC | Mode::REPORT_ASSOCIATED_TEXT) {
        return codepoints(text).map_or_else(Vec::new, |points| format!("\x1b[0;;{points}u").into_bytes());
    }
    text.as_bytes().to_vec()
}

fn single(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

fn ctrl(c: char) -> char {
    match c {
        'a'..='z' | 'A'..='Z' | '['..='_' => (c as u8 & 31) as char,
        ' ' | '@' | '2' => '\0',
        '3'..='7' => (c as u8 - b'3' + 27) as char,
        '~' => '\x1e',
        '/' => '\x1f',
        '?' | '8' => '\x7f',
        _ => c,
    }
}

fn codepoints(text: &str) -> Option<String> {
    let points = text.chars().filter(|c| !c.is_control()).map(|c| (c as u32).to_string()).collect::<Vec<_>>();
    (!points.is_empty()).then(|| points.join(":"))
}

fn sequence(mut number: String, end: char, modifiers: u8, event: &str, text: Option<String>) -> Vec<u8> {
    if modifiers != 1 || !event.is_empty() {
        number.push(';');
        number.push_str(&modifiers.to_string());
        number.push_str(event);
    } else if text.is_some() {
        number.push(';');
    }
    if let Some(text) = text {
        number.push(';');
        number.push_str(&text);
    }
    format!("\x1b[{number}{end}").into_bytes()
}

fn function(name: &str, kitty: bool, all: bool, modifiers: &mut u8) -> Option<(u32, char)> {
    Some(match name {
        "up" => (1, 'A'),
        "down" => (1, 'B'),
        "right" => (1, 'C'),
        "left" => (1, 'D'),
        "home" => (1, 'H'),
        "end" => (1, 'F'),
        "insert" => (2, '~'),
        "delete" => (3, '~'),
        "pageup" => (5, '~'),
        "pagedown" => (6, '~'),
        "menu" if !kitty => (29, '~'),
        _ if name.starts_with('f') => {
            let mut n: u32 = name[1..].parse().ok()?;
            if n == 0 || n > if kitty { 35 } else { 24 } {
                return None;
            }
            if n > 12 {
                if kitty {
                    return Some((57363 + n, 'u'));
                }
                // xterm's next twelve function keys are the first twelve with Shift.
                n -= 12;
                *modifiers = ((*modifiers - 1) | 1) + 1;
            }
            match n {
                // CSI R is already a cursor position report.
                3 if kitty => (13, '~'),
                1..=4 => (1, (b'P' + n as u8 - 1) as char),
                _ => ([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5], '~'),
            }
        }
        _ if kitty => {
            let number = match name {
                "caps_lock" | "capslock" => 57358,
                "scroll_lock" | "scrolllock" => 57359,
                "num_lock" | "numlock" => 57360,
                "print" | "printscreen" => 57361,
                "pause" => 57362,
                "menu" => 57363,
                // GPUI drops the keypad prefix where it cannot distinguish these keys.
                "kp_decimal" | "decimal" => 57409,
                "kp_divide" | "divide" => 57410,
                "kp_multiply" | "multiply" => 57411,
                "kp_subtract" | "subtract" => 57412,
                "kp_add" | "add" => 57413,
                "kp_enter" => 57414,
                "kp_equal" | "equal" => 57415,
                "kp_separator" | "separator" => 57416,
                "kp_left" => 57417,
                "kp_right" => 57418,
                "kp_up" => 57419,
                "kp_down" => 57420,
                "kp_pageup" => 57421,
                "kp_pagedown" => 57422,
                "kp_home" => 57423,
                "kp_end" => 57424,
                "kp_insert" => 57425,
                "kp_delete" => 57426,
                "kp_begin" | "begin" => return Some((1, 'E')),
                "media_play" | "xf86audioplay" => 57428,
                "media_pause" | "xf86audiopause" => 57429,
                "media_play_pause" => 57430,
                "media_reverse" => 57431,
                "media_stop" | "xf86audiostop" => 57432,
                "media_fast_forward" | "xf86audioforward" => 57433,
                "media_rewind" | "xf86audiorewind" => 57434,
                "media_track_next" | "xf86audionext" => 57435,
                "media_track_previous" | "xf86audioprev" => 57436,
                "media_record" | "xf86audiorecord" => 57437,
                "lower_volume" | "xf86audiolowervolume" => 57438,
                "raise_volume" | "xf86audioraisevolume" => 57439,
                "mute_volume" | "xf86audiomute" => 57440,
                _ if matches!(name.as_bytes(), [b'k', b'p', b'_', b'0'..=b'9']) => 57399 + u32::from(name.as_bytes()[3] - b'0'),
                _ if !all => return None,
                "shift_l" => 57441,
                "control_l" => 57442,
                "alt_l" => 57443,
                "super_l" => 57444,
                "hyper_l" => 57445,
                "meta_l" => 57446,
                "shift_r" => 57447,
                "control_r" => 57448,
                "alt_r" => 57449,
                "super_r" => 57450,
                "hyper_r" => 57451,
                "meta_r" => 57452,
                "iso_level3_shift" => 57453,
                "iso_level5_shift" => 57454,
                _ => return None,
            };
            (number, 'u')
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_keys_follow_cursor_mode_and_modifiers() {
        for (name, plain, modified) in [
            ("up", "\x1bOA", "\x1b[1;5A"),
            ("end", "\x1bOF", "\x1b[1;5F"),
            ("pageup", "\x1b[5~", "\x1b[5;5~"),
            ("f1", "\x1bOP", "\x1b[1;5P"),
            ("f12", "\x1b[24~", "\x1b[24;5~"),
            ("f24", "\x1b[24;2~", "\x1b[24;6~"),
        ] {
            let key = Key { name, ..Key::default() };
            assert_eq!(bytes(&key, Mode::APP_CURSOR).unwrap(), plain.as_bytes());
            assert_eq!(bytes(&Key { control: true, ..key }, Mode::APP_CURSOR).unwrap(), modified.as_bytes());
            assert_eq!(bytes(&Key { press: Press::Up, ..key }, Mode::NONE), Some(vec![]));
        }
    }

    #[test]
    fn text_goes_through_the_input_method_unless_the_key_is_a_shortcut() {
        let key = Key { name: "a", shift: true, text: Some("A"), ..Key::default() };
        assert_eq!(bytes(&key, Mode::NONE), None);
        assert_eq!(bytes(&Key { alt: true, ..key }, Mode::NONE).unwrap(), b"\x1bA");
        assert_eq!(bytes(&Key { alt: true, control: true, ..key }, Mode::NONE).unwrap(), [27, 1]);
        for (name, byte) in [("space", 0), ("2", 0), ("3", 27), ("4", 28), ("5", 29), ("6", 30), ("7", 31), ("8", 127), ("?", 127), ("/", 31), ("backspace", 8)]
        {
            assert_eq!(bytes(&Key { name, control: true, ..Key::default() }, Mode::NONE).unwrap(), [byte]);
        }
    }

    #[test]
    fn disambiguation_leaves_a_way_to_type_reset() {
        let mode = Mode::DISAMBIGUATE_ESC_CODES | Mode::REPORT_EVENT_TYPES;
        for (name, code) in [("enter", 13), ("tab", 9), ("backspace", 127)] {
            let key = Key { name, ..Key::default() };
            assert_eq!(bytes(&key, mode).unwrap(), [code]);
            assert_eq!(bytes(&Key { press: Press::Up, ..key }, mode), Some(vec![]));
            assert_eq!(bytes(&Key { shift: true, ..key }, mode).unwrap(), format!("\x1b[{code};2u").as_bytes());
        }
        for (name, expected) in [("escape", "\x1b[27u"), ("f3", "\x1b[13~"), ("f13", "\x1b[57376u"), ("f24", "\x1b[57387u"), ("up", "\x1b[A")] {
            assert_eq!(bytes(&Key { name, ..Key::default() }, mode).unwrap(), expected.as_bytes());
        }
    }

    #[test]
    fn modifier_keys_require_all_keys_and_arrows_report_releases() {
        let mode = Mode::DISAMBIGUATE_ESC_CODES | Mode::REPORT_EVENT_TYPES;
        let shift = Key { name: "shift_l", shift: true, ..Key::default() };
        assert_eq!(bytes(&shift, mode), None);
        assert_eq!(bytes(&shift, mode | Mode::REPORT_ALL_KEYS_AS_ESC).unwrap(), b"\x1b[57441;2u");
        let up = Key { name: "up", press: Press::Up, ..Key::default() };
        assert_eq!(bytes(&up, mode).unwrap(), b"\x1b[1;1:3A");
        assert_eq!(bytes(&Key { name: "kp_9", ..up }, mode).unwrap(), b"\x1b[57408;1:3u");
        assert_eq!(bytes(&Key { name: "c", control: true, ..Key::default() }, mode).unwrap(), b"\x1b[99;5u");
    }

    #[test]
    fn only_presses_and_repeats_have_associated_text() {
        let key = Key { name: "a", text: Some("A"), shift: true, ..Key::default() };
        let mode = Mode::KITTY_KEYBOARD_PROTOCOL;
        assert_eq!(bytes(&key, mode).unwrap(), b"\x1b[97:65;2;65u");
        assert_eq!(bytes(&Key { press: Press::Again, ..key }, mode).unwrap(), b"\x1b[97:65;2:2;65u");
        assert_eq!(bytes(&Key { press: Press::Up, ..key }, mode).unwrap(), b"\x1b[97:65;2:3u");
        assert_eq!(text("a한", mode), b"\x1b[0;;97:54620u");
        assert_eq!(text("a한", Mode::REPORT_ALL_KEYS_AS_ESC), "a한".as_bytes());
    }
}
