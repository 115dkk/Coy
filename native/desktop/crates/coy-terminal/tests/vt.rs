//! Small terminal programs with a known result.

use std::hint::black_box;
use std::time::Instant;

use coy_terminal::find::{Finder, Query};
use coy_terminal::links::Target;
use coy_terminal::{Event, Kind, Mode, Palette, Rgb, Screen, Side, Size, Span, Underline};

fn terminal(columns: usize, lines: usize) -> Screen {
    let palette = Palette { ink: Rgb(200, 200, 200), ground: Rgb(0, 0, 0), cursor: Rgb(0, 255, 0), ansi: [Rgb(155, 155, 155); 16] };
    Screen::new(Size { columns, lines }, palette)
}

fn row(screen: &mut Screen, line: i32) -> String {
    screen.select(Kind::Cells, screen.cell(line, 0), Side::Left);
    screen.extend(screen.cell(line, usize::MAX), Side::Right);
    let text = screen.selected().unwrap_or_default();
    screen.deselect();
    text
}

#[test]
fn movement_stops_at_the_edges_and_tabs_reach_the_next_stop() {
    let mut screen = terminal(12, 4);
    screen.feed(b"\x1b[99;99HX\x1b[99A\x1b[99DY\tZ");
    assert_eq!(row(&mut screen, 0), "Y\tZ");
    assert_eq!(row(&mut screen, 3), "           X");
    screen.feed(b"\x1b[2B\x1b[3D!\x1b[99C\x1b[99B");
    assert_eq!(row(&mut screen, 2), "      !");
    assert_eq!(screen.feed(b"\x1b[c\x1b[6n"), [Event::Answer("\x1b[?6c".into()), Event::Answer("\x1b[4;12R".into())]);
}

#[test]
fn origin_and_scrolling_stay_between_the_margins() {
    let mut screen = terminal(8, 5);
    screen.feed(b"a\r\nb\r\nc\r\nd\r\ne\x1b[2;4r\x1b[?6h\x1b[H1\x1b[3;1H3\r\n4");
    assert!(screen.mode().contains(Mode::ORIGIN));
    assert_eq!((0..5).map(|n| row(&mut screen, n)).collect::<Vec<_>>(), ["a", "c", "3", "4", "e"]);
    screen.feed(b"\x1b[?6l\x1b[HX");
    assert_eq!(row(&mut screen, 0), "X");
}

#[test]
fn characters_and_lines_can_be_inserted_and_deleted() {
    let mut screen = terminal(10, 4);
    screen.feed(b"abcd\r\nnext\x1b[1;2H\x1b[2@XY\x1b[P");
    assert_eq!(row(&mut screen, 0), "aXYcd");
    screen.feed(b"\x1b[H\x1b[L");
    assert_eq!(row(&mut screen, 1), "aXYcd");
    screen.feed(b"\x1b[2;1H\x1b[M");
    assert_eq!(row(&mut screen, 1), "next");
}

#[test]
fn a_syllable_wraps_before_the_last_column_and_reflows() {
    let mut screen = terminal(5, 3);
    screen.feed("abcd한글!".as_bytes());
    let view = screen.view();
    assert_eq!(view.rows[0].runs[0].text, "abcd");
    assert_eq!(view.rows[1].runs[0].column, 0);
    assert_eq!(view.rows[1].runs[2].column, 4);
    screen.resize(Size { columns: 12, lines: 3 });
    assert_eq!(row(&mut screen, 0), "abcd한글!");
    screen.resize(Size { columns: 6, lines: 3 });
    screen.scroll(coy_terminal::Scroll::Top);
    assert_eq!(row(&mut screen, 0), "abcd한");
    assert_eq!(row(&mut screen, 1), "글!");
}

#[test]
fn the_alternate_screen_has_its_own_contents_and_keyboard_flags() {
    let mut screen = terminal(10, 3);
    screen.feed(b"main\x1b[>1u\x1b[?1049h\x1b[H\x1b[>31u\x1b(0lqk\x1b(B");
    assert!(screen.mode().contains(Mode::ALT_SCREEN | Mode::KITTY_KEYBOARD_PROTOCOL));
    assert_eq!(screen.view().rows[0].signs.iter().map(|s| s.sign).collect::<String>(), "┌─┐");
    screen.feed(b"\x1b[?1049l");
    assert_eq!(screen.mode() & Mode::KITTY_KEYBOARD_PROTOCOL, Mode::DISAMBIGUATE_ESC_CODES);
    assert_eq!(row(&mut screen, 0), "main");
}

#[test]
fn sgr_distinguishes_all_five_underlines() {
    let mut screen = terminal(20, 1);
    screen.feed(b"\x1b[1;3;9;58;2;5;10;15;4:1ma\x1b[4:2mb\x1b[4:3mc\x1b[4:4md\x1b[4:5me\x1b[mf");
    let view = screen.view();
    let runs = &view.rows[0].runs;
    for (i, kind) in [Underline::Single, Underline::Double, Underline::Curly, Underline::Dotted, Underline::Dashed].into_iter().enumerate() {
        assert_eq!(runs[i].underline, Some((kind, Rgb(5, 10, 15))));
        assert!(runs[i].bold && runs[i].italic && runs[i].strike);
    }
    assert_eq!(runs[5].underline, None);
}

#[test]
fn synchronized_frames_are_held_until_the_end_or_release() {
    let mut screen = terminal(10, 2);
    screen.feed(b"a\x1b[?2026hb\x07");
    assert!(screen.held_until().is_some());
    assert_eq!(row(&mut screen, 0), "a");
    assert_eq!(screen.release(), [Event::Bell]);
    assert_eq!(row(&mut screen, 0), "ab");
    assert!(screen.held_until().is_none());
    screen.feed(b"\x1b[?2026hc\x1b[?2026l");
    assert_eq!(row(&mut screen, 0), "abc");
    assert!(screen.held_until().is_none());
}

#[test]
fn titles_stack_and_the_clipboard_is_write_only() {
    let mut screen = terminal(10, 2);
    let events = screen.feed(b"\x1b]2; One \x07\x1b[22;0t\x1b]2;Two\x07\x1b[23;0t\x1b]2;  \x07\x1b]52;c;YQ==\x07\x1b]52;c;?\x07");
    let title = |s: &str| Event::Title(Some(s.to_owned()));
    assert_eq!(events, [title("One"), title("Two"), title("One"), Event::Title(None), Event::Copy("a".into())]);
}

#[test]
fn colour_queries_use_the_colour_at_the_time_of_the_query() {
    let mut screen = terminal(10, 2);
    let events = screen.feed(b"\x1b]11;?\x07\x1b]11;#112233\x07\x1b]11;?\x07\x1b]12;?\x07\x1b]4;1;#010203\x07\x1b]4;1;?\x07");
    let answer = |s: &str| Event::Answer(format!("\x1b]{s}\x07"));
    assert_eq!(events, [answer("11;rgb:0000/0000/0000"), answer("11;rgb:1111/2222/3333"), answer("12;rgb:0000/ffff/0000"), answer("4;1;rgb:0101/0202/0303")]);
}

#[test]
fn an_explicit_link_takes_precedence_and_only_visible_rows_are_marked() {
    let mut screen = terminal(6, 2);
    screen.feed(b"\x1b]8;;https://target\x1b\\https://abc.com\x1b]8;;\x1b\\!");
    let (target, spans) = screen.link(screen.cell(1, 1)).unwrap();
    assert_eq!(target, Target::Web("https://target".into()));
    assert_eq!(spans, [Span { row: 0, columns: 0..6 }, Span { row: 1, columns: 0..3 }]);
    assert!(screen.link(screen.cell(1, 5)).is_none());
}

#[test]
#[ignore]
fn speed() {
    const HISTORY: usize = 10_000;
    let mut screen = terminal(200, 60);
    for (name, line) in [("plain", "a line of plain text "), ("colour", "\x1b[32mgreen\x1b[0m white "), ("Korean", "설정을 읽는다 ")] {
        let data = (line.repeat(8) + "\r\n").repeat(HISTORY + 60);
        let start = Instant::now();
        screen.feed(data.as_bytes());
        println!("{name}: {:.2} MB/s", data.len() as f64 / start.elapsed().as_secs_f64() / 1e6);
    }
    let start = Instant::now();
    for _ in 0..100 {
        black_box(screen.view());
    }
    println!("200x60 view: {:?}", start.elapsed() / 100);
    let start = Instant::now();
    screen.resize(Size { columns: 150, lines: 60 });
    println!("another width for {} lines: {:?}", screen.history(), start.elapsed());
    screen.resize(Size { columns: 200, lines: 60 });
    assert_eq!(screen.history(), HISTORY);
    let finder = Finder::new(&Query { text: "설정".to_owned(), ..Query::default() }).unwrap();
    let start = Instant::now();
    let mut pages = Vec::new();
    let mut row = -(HISTORY as i32);
    loop {
        let (page, next) = screen.page(row..row + 500);
        pages.push(page);
        let Some(next) = next else {
            break;
        };
        row = next;
    }
    println!("{} pages: {:?}", pages.len(), start.elapsed());
    let start = Instant::now();
    let count: usize = pages.iter().map(|page| finder.matches(page).len()).sum();
    println!("{count} matches: {:?}", start.elapsed());
    assert_eq!(count, 8 * (HISTORY + 59));
}
