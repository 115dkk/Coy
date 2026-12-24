//! The mouse as the bytes that a program reads that asked for it.

use crate::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Press,
    Release,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    /// The one that is pressed, or held while it moves; `None` for a move without one.
    pub button: Option<Button>,
    pub deed: Deed,
    /// The cell under it on the screen, from 0.
    pub column: usize,
    pub line: usize,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

/// Whether the program wants to hear of the mouse at all. It then has the wheel and the clicks, unless the person holds Shift.
pub fn is_wanted(mode: Mode) -> bool {
    mode.intersects(Mode::MOUSE_MODE)
}

/// `None` when the program did not ask for this.
pub fn bytes(mouse: Mouse, mode: Mode) -> Option<Vec<u8>> {
    if !is_wanted(mode) {
        return None;
    }
    let moving = mouse.deed == Deed::Move;
    if moving && !(mode.contains(Mode::MOUSE_MOTION) || mouse.button.is_some() && mode.contains(Mode::MOUSE_DRAG)) {
        return None;
    }
    let button = match mouse.button {
        Some(Button::Left) => 0,
        Some(Button::Middle) => 1,
        Some(Button::Right) => 2,
        Some(Button::WheelUp) => 64,
        Some(Button::WheelDown) => 65,
        Some(Button::WheelLeft) => 66,
        Some(Button::WheelRight) => 67,
        None if moving => 3,
        None => return None,
    };
    let release = mouse.deed == Deed::Release;
    let modifiers = 4 * mouse.shift as u8 + 8 * mouse.alt as u8 + 16 * mouse.control as u8 + 32 * moving as u8;
    let x = mouse.column.checked_add(1)?;
    let y = mouse.line.checked_add(1)?;
    if mode.contains(Mode::SGR_MOUSE) {
        let end = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{x};{y}{end}", button + modifiers).into_bytes());
    }
    let mut out = b"\x1b[M".to_vec();
    out.push(32 + modifiers + if release { 3 } else { button });
    for n in [x, y] {
        if n <= 223 && !mode.contains(Mode::UTF8_MOUSE) {
            out.push(32 + n as u8);
        } else if n <= 2015 && mode.contains(Mode::UTF8_MOUSE) {
            out.extend_from_slice(char::from_u32(32 + n as u32)?.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            return None;
        }
    }
    Some(out)
}

/// What the wheel sends to a program that fills the screen and did not ask for the mouse (`less`, `man`): arrow keys, `lines` of them, up
/// when positive. `None` where the wheel scrolls the history.
pub fn wheel_as_keys(lines: i32, mode: Mode) -> Option<Vec<u8>> {
    if is_wanted(mode) || !mode.contains(Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL) {
        return None;
    }
    let prefix = if mode.contains(Mode::APP_CURSOR) { b'O' } else { b'[' };
    Some([27, prefix, if lines > 0 { b'A' } else { b'B' }].repeat(lines.unsigned_abs() as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_need_permission_and_releases_keep_the_button_only_in_sgr() {
        let mut mouse = Mouse { button: Some(Button::Right), deed: Deed::Move, column: 222, line: 0, shift: true, alt: true, control: true };
        let click = Mode::MOUSE_REPORT_CLICK;
        assert_eq!(bytes(mouse, click), None);
        assert_eq!(bytes(mouse, Mode::MOUSE_DRAG | Mode::SGR_MOUSE).unwrap(), b"\x1b[<62;223;1M");
        mouse.deed = Deed::Release;
        assert_eq!(bytes(mouse, click | Mode::SGR_MOUSE).unwrap(), b"\x1b[<30;223;1m");
        assert_eq!(bytes(mouse, click).unwrap(), b"\x1b[M?\xff!");
        mouse.column += 1;
        assert_eq!(bytes(mouse, click), None);
        assert_eq!(bytes(mouse, click | Mode::UTF8_MOUSE).unwrap(), "\x1b[M?Ā!".as_bytes());
        mouse.button = None;
        mouse.deed = Deed::Move;
        assert_eq!(bytes(mouse, Mode::MOUSE_DRAG), None);
        assert_eq!(bytes(mouse, Mode::MOUSE_MOTION | Mode::SGR_MOUSE).unwrap(), b"\x1b[<63;224;1M");
    }

    #[test]
    fn the_wheel_has_four_directions() {
        let mode = Mode::MOUSE_REPORT_CLICK | Mode::SGR_MOUSE;
        for (n, button) in [Button::WheelUp, Button::WheelDown, Button::WheelLeft, Button::WheelRight].into_iter().enumerate() {
            let mouse = Mouse { button: Some(button), deed: Deed::Press, column: 4, line: 2, shift: false, alt: false, control: false };
            assert_eq!(bytes(mouse, mode).unwrap(), format!("\x1b[<{};5;3M", 64 + n).as_bytes());
            assert_eq!(bytes(mouse, Mode::SGR_MOUSE), None);
        }
    }

    #[test]
    fn the_wheel_becomes_arrows_only_without_mouse_reporting() {
        let mode = Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL;
        assert_eq!(wheel_as_keys(2, mode | Mode::APP_CURSOR).unwrap(), b"\x1bOA\x1bOA");
        assert_eq!(wheel_as_keys(-1, mode).unwrap(), b"\x1b[B");
        assert_eq!(wheel_as_keys(1, mode | Mode::MOUSE_DRAG), None);
        assert_eq!(wheel_as_keys(1, Mode::ALTERNATE_SCROLL), None);
    }
}
