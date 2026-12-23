//! Real programs, stopped while their screen was still up.

use coy_terminal::palette::{READABLE, readable};
use coy_terminal::{Fill, Palette, Rgb, Screen, Size, View};

fn palette() -> Palette {
    let mut ansi = [Rgb(255, 255, 255); 16];
    ansi[..8].copy_from_slice(&[
        Rgb(0, 0, 0),
        Rgb(205, 0, 0),
        Rgb(0, 205, 0),
        Rgb(205, 205, 0),
        Rgb(0, 0, 238),
        Rgb(205, 0, 205),
        Rgb(0, 205, 205),
        Rgb(229, 229, 229),
    ]);
    Palette { ink: Rgb(220, 220, 220), ground: Rgb(18, 18, 18), cursor: Rgb(255, 255, 255), ansi }
}

fn recorded(output: &[u8], columns: usize, lines: usize) -> View {
    let size = Size { columns, lines };
    let mut whole = Screen::new(size, palette());
    whole.feed(output);
    let mut split = Screen::new(size, palette());
    for byte in output {
        split.feed(std::slice::from_ref(byte));
    }
    let view = whole.view();
    assert_eq!(view, split.view());
    view
}

fn text(view: &View, row: usize) -> String {
    let mut s = String::new();
    let mut column = 0;
    for run in &view.rows[row].runs {
        s.extend(std::iter::repeat_n(' ', run.column - column));
        s.push_str(&run.text);
        column = run.column + run.cells;
    }
    s
}

#[test]
fn columns_align_after_korean_file_names() {
    let view = recorded(include_bytes!("recorded/ls.out"), 80, 24);
    assert_eq!(text(&view, 0), " main.rs     값없이닭볶음탕.txt  '사진 모음'   인사.sh");
    assert_eq!(text(&view, 1), " plain.txt   부산-3일.zip         여행         준비물.md");
    let p = palette();
    for (row, name, column, index) in [(0, "사", 34, 4), (0, "인", 47, 2), (1, "부", 13, 1), (1, "여", 34, 4), (1, "준", 47, 3)] {
        let run = view.rows[row].runs.iter().find(|run| run.text == name).unwrap();
        assert_eq!(run.column, column, "{name}");
        assert_eq!(run.ink, readable(p.ansi[index], p.ground, READABLE));
        assert_eq!(run.bold, index != 3);
    }
    let cursor = view.cursor.unwrap();
    assert_eq!((cursor.row, cursor.column), (2, 0));
}

#[test]
fn long_listings_leave_the_extension_after_both_cells_of_the_last_syllable() {
    let view = recorded(include_bytes!("recorded/ls-long.out"), 80, 24);
    assert_eq!(text(&view, 0), "total 20");
    assert_eq!(text(&view, 3), "-rw-r--r-- 1 root root    0 2026  값없이닭볶음탕.txt");
    assert_eq!(view.rows[3].runs.last().unwrap().column, 48);
    assert_eq!(text(&view, 5), "drwxr-xr-x 2 root root 4096 2026 '사진 모음'");
    assert_eq!(view.rows[7].runs.last().unwrap().column, 38);
    assert_eq!(view.cursor.unwrap().row, 9);
}

#[test]
fn vim_leaves_the_visual_bar_over_the_wide_text() {
    let view = recorded(include_bytes!("recorded/vim.out"), 80, 24);
    assert_eq!(text(&view, 1), "  2     // 설정을 읽는다");
    assert_eq!(text(&view, 2), "  3     let name = \"다람쥐\" 쳇바퀴;");
    assert_eq!(text(&view, 23), "-- VISUAL LINE --");
    assert_eq!(view.rows[2].runs.iter().find(|r| r.text == "let").unwrap().ink, Rgb(175, 95, 0));
    assert_eq!(view.rows[2].fills, [Fill { column: 4, cells: 28, ink: palette().ansi[7] }, Fill { column: 34, cells: 2, ink: palette().ansi[7] }]);
    let cursor = view.cursor.unwrap();
    assert_eq!((cursor.row, cursor.column, cursor.under.as_str()), (2, 32, "퀴"));
}

#[test]
fn htop_has_a_bar_of_function_keys_and_no_cursor() {
    let view = recorded(include_bytes!("recorded/htop.out"), 100, 24);
    assert!(text(&view, 1).contains("Tasks:"));
    let bar = text(&view, 23);
    assert!(bar.starts_with("F1Help  F2Setup ") && bar.ends_with("F10Quit"));
    assert_eq!(view.rows[23].fills[0], Fill { column: 2, cells: 6, ink: palette().ansi[6] });
    assert_eq!(view.rows[23].runs[1].ink, Rgb(0, 0, 0));
    assert!(view.cursor.is_none());
}

#[test]
fn less_scrolls_to_its_prompt() {
    let view = recorded(include_bytes!("recorded/less.out"), 60, 10);
    assert_eq!(text(&view, 9), ":");
    assert!(view.rows.iter().any(|row| row.runs.iter().any(|r| r.text.contains("time.sleep(0.2)"))));
    let cursor = view.cursor.unwrap();
    assert_eq!((cursor.row, cursor.column), (9, 1));
}
