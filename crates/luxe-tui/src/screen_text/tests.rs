use super::*;
use crate::app::Msg;
use crate::mouse::{TextHit, TextSurface};
use luxe_core::config::Config;
use luxe_core::keymap::KeyMap;
use ratatui::buffer::Buffer;

fn app() -> App {
    let (tx, _rx) = tokio::sync::mpsc::channel(4);
    App::new(tx, KeyMap::defaults(), Config { theme: Some("nord".into()), ..Config::default() })
}

/// A buffer with `rows` drawn from its top-left corner, a border column to the left of the text.
fn drawn(rows: &[&str]) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, 20, 4));
    for (y, row) in (0..).zip(rows) {
        buf.set_string(0, y, "│", Style::default());
        buf.set_string(1, y, row, Style::default());
    }
    buf
}

/// The text area right of the border column.
const TEXT: Rect = Rect { x: 1, y: 0, width: 19, height: 4 };

fn hit(line: usize, column: usize) -> TextHit {
    let surface = TextSurface::Screen(ScreenArea::ReviewDiff);
    TextHit { surface, point: TextPoint::new(line, column), pin: None }
}

/// Wide glyphs take two cells, and the word after them is found where it was drawn. Breaks if the
/// read-back keeps a wide glyph's trailing cell, which shifts every column after it.
#[test]
fn a_double_click_after_wide_glyphs_selects_the_word_drawn_there() {
    let mut app = app();
    publish(&mut drawn(&["ab 中文 cd"]), &app, TEXT, ScreenArea::ReviewDiff);
    // a b ␠ 中中 文文 ␠ c d: "cd" starts at column 8
    app.update(Msg::BeginTextSelection { hit: hit(0, 8), span: SelectionSpan::Word });
    assert_eq!(selected_text(&app).as_deref(), Some("cd"));
}

/// A drag copies the rows it crossed, trailing blanks trimmed, and nothing outside the area: the
/// border left of it stays off the clipboard.
#[test]
fn a_drag_copies_the_rows_it_crossed_and_nothing_outside_the_area() {
    let mut app = app();
    publish(&mut drawn(&["first line", "second line"]), &app, TEXT, ScreenArea::ReviewDiff);
    app.update(Msg::BeginTextSelection { hit: hit(0, 6), span: SelectionSpan::Caret });
    app.update(Msg::ExtendTextSelection { hit: hit(1, 6) });
    app.update(Msg::CopySelection);
    assert_eq!(app.outbox.copy.as_deref(), Some("line\nsecond"));
}

/// The next frame paints the covered cells and only those.
#[test]
fn the_selection_is_painted_on_the_cells_it_covers() {
    let mut app = app();
    publish(&mut drawn(&["select me"]), &app, TEXT, ScreenArea::ReviewDiff);
    app.update(Msg::BeginTextSelection { hit: hit(0, 7), span: SelectionSpan::Word });
    let mut buf = drawn(&["select me"]);
    publish(&mut buf, &app, TEXT, ScreenArea::ReviewDiff);
    let selected = app.theme_styles.selected_bg.bg;
    let painted: String = (0..20)
        .filter(|&x| buf[(x, 0)].bg == selected.unwrap())
        .map(|x| buf[(x, 0)].symbol().to_owned())
        .collect();
    assert_eq!(painted, "me");
}

/// A selection in an area that is no longer drawn is not live: Esc goes to whatever the reader
/// meant it for, and copy has nothing to take.
#[test]
fn a_selection_leaves_with_its_area() {
    let mut app = app();
    publish(&mut drawn(&["gone soon"]), &app, TEXT, ScreenArea::GithubPost);
    let surface = TextSurface::Screen(ScreenArea::GithubPost);
    let hit = TextHit { surface, point: TextPoint::new(0, 0), pin: None };
    app.update(Msg::BeginTextSelection { hit, span: SelectionSpan::Line });
    assert!(app.text_selection_is_active());
    app.hit.borrow_mut().clear();
    assert!(!app.text_selection_is_active());
    assert_eq!(selected_text(&app), None);
}

/// A selection in one area is never painted in another.
#[test]
fn another_area_is_left_unpainted() {
    let mut app = app();
    publish(&mut drawn(&["text"]), &app, TEXT, ScreenArea::ReviewDiff);
    app.update(Msg::BeginTextSelection { hit: hit(0, 0), span: SelectionSpan::Line });
    let mut buf = drawn(&["text"]);
    publish(&mut buf, &app, TEXT, ScreenArea::ReviewGuide);
    assert_ne!(buf[(1, 0)].bg, app.theme_styles.selected_bg.bg.unwrap());
}
