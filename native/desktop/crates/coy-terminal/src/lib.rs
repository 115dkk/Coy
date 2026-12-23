//! A terminal without its window. The program and its pty live in the core; this crate takes the bytes that come from there and keeps the
//! grid ([`Screen`]), says what is to be drawn of it ([`View`]), and turns keys, the mouse and what is pasted into the bytes that go back.
//! It starts nothing, knows no window and has no thread of its own.

pub mod boxes;
pub mod find;
pub mod keys;
pub mod links;
pub mod mouse;
pub mod palette;
pub mod paste;
mod screen;
mod view;

pub use alacritty_terminal::index::{Column, Line, Point, Side};
pub use alacritty_terminal::term::TermMode as Mode;
pub use palette::{Palette, Rgb};
pub use screen::{Event, Fair, HISTORY, Kind, Page, Screen, Scroll, Size};
pub use view::{Cursor, Fill, Row, Run, Shape, Sign, Span, Underline, View};
