//! Screen selection — dragging over the review's panes and the GitHub dialogs, and copying it.

use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

const WIDTH: u16 = 140;
const HEIGHT: u16 = 40;

/// The ready review, drawn once so its panes publish their text.
fn review() -> (App, TestBackend, Buffer) {
    let backend = test_backend(WIDTH, HEIGHT);
    let mut app = seeded_app("nord", FixtureScenario::GuidedReviewReady).expect("a review fixture");
    app.update(Msg::TerminalResized { width: WIDTH, height: HEIGHT });
    let buffer = render_app(&mut app, &backend);
    (app, backend, buffer)
}

/// The screen cell where `needle` starts, searching right of the guide rail.
fn cell_of(buffer: &Buffer, needle: &str) -> (u16, u16) {
    let row = row_containing(buffer, needle, WIDTH, HEIGHT);
    (column_of(&row_text(buffer, row, WIDTH), needle), row)
}

fn mouse(app: &mut App, kind: MouseEventKind, (column, row): (u16, u16)) {
    let action = route_mouse(app, &MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    apply(app, action);
}

/// Presses at `from`, drags to `to` and lets go there.
fn drag(app: &mut App, from: (u16, u16), to: (u16, u16)) {
    mouse(app, MouseEventKind::Down(MouseButton::Left), from);
    mouse(app, MouseEventKind::Drag(MouseButton::Left), to);
    mouse(app, MouseEventKind::Up(MouseButton::Left), to);
}

/// The open menu's labels, top to bottom.
fn menu_labels(app: &App) -> Vec<String> {
    let items = app.overlays.context_menu.as_ref().map(|menu| menu.items.clone());
    items.unwrap_or_default().into_iter().map(|item| item.label).collect()
}

/// A drag from one line of code to the next copies the code alone: the line numbers and diff
/// signs down the left stay off the clipboard. Breaks if the diff stops publishing its text, or
/// publishes it without its gutter.
#[test]
fn a_drag_over_the_review_diff_copies_its_code() {
    let (mut app, backend, buffer) = review();
    let from = cell_of(&buffer, "pub category: NotificationCategory");
    let (title, row) = cell_of(&buffer, "pub title: String");
    drag(&mut app, from, (title + "pub title".len() as u16, row));
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    assert_eq!(
        app.outbox.copy.as_deref(),
        Some("pub category: NotificationCategory,\n    pub title")
    );
}

/// The selection is drawn where it was made.
#[test]
fn a_review_diff_selection_is_painted() {
    let (mut app, backend, buffer) = review();
    let (x, y) = cell_of(&buffer, "pub title: String");
    drag(&mut app, (x, y), (x + 3, y));
    let buffer = render_app(&mut app, &backend);
    let selected = app.theme_styles.selected_bg.bg;
    let selected = selected.expect("a selection color");
    assert_eq!(buffer[(x, y)].bg, selected);
    assert_ne!(buffer[(x + 3, y)].bg, selected, "the end is open");
}

/// A right-click on the selection offers Copy, ahead of the comment menu the row has.
#[test]
fn a_right_click_on_a_review_selection_offers_copy() {
    let (mut app, backend, buffer) = review();
    let (x, y) = cell_of(&buffer, "pub title: String");
    drag(&mut app, (x, y), (x + 9, y));
    render_app(&mut app, &backend);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Right), (x + 2, y));
    assert_eq!(menu_labels(&app), ["Copy", "Clear the selection"]);
    app.update(Msg::ChooseMenuItem(0));
    assert_eq!(app.outbox.copy.as_deref(), Some("pub title"));
}

/// Without a selection, a right-click on a diff row still opens that row's comment menu.
#[test]
fn a_right_click_on_a_diff_row_without_a_selection_keeps_its_menu() {
    let (mut app, _backend, buffer) = review();
    let at = cell_of(&buffer, "pub title: String");
    mouse(&mut app, MouseEventKind::Down(MouseButton::Right), at);
    let labels = menu_labels(&app);
    assert!(!labels.is_empty() && !labels.contains(&"Copy".to_owned()), "{labels:?}");
}

/// A plain click on a diff row still puts the cursor there: the press waits for the release to
/// tell a click from a drag, then acts.
#[test]
fn a_click_on_a_diff_row_still_moves_the_cursor() {
    let (mut app, _backend, buffer) = review();
    let (column, row) = cell_of(&buffer, "fn category_name");
    let at = |kind| MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
    let press = route_mouse(&mut app, &at(MouseEventKind::Down(MouseButton::Left)));
    apply(&mut app, press);
    match route_mouse(&mut app, &at(MouseEventKind::Up(MouseButton::Left))) {
        RouteAction::Msg(message) => {
            assert!(matches!(*message, Msg::GuidedReviewSelectDiffRow(_)), "{message:?}")
        }
        other => panic!("the release should pick the row, got {other:?}"),
    }
    assert!(!app.text_selection_is_active());
}

/// The wheel moves the text, so it lets the selection go rather than leave it over other words.
#[test]
fn the_wheel_drops_a_review_selection() {
    let (mut app, backend, buffer) = review();
    let (x, y) = cell_of(&buffer, "pub title: String");
    drag(&mut app, (x, y), (x + 9, y));
    render_app(&mut app, &backend);
    assert!(app.text_selection_is_active());
    mouse(&mut app, MouseEventKind::ScrollDown, (x, y));
    assert!(!app.text_selection_is_active());
}

/// A key that moves the review drops the selection and still moves it; Esc only drops it.
#[test]
fn a_key_drops_a_review_selection_and_still_acts() {
    let (mut app, backend, buffer) = review();
    let (x, y) = cell_of(&buffer, "pub title: String");
    drag(&mut app, (x, y), (x + 9, y));
    render_app(&mut app, &backend);
    app.update(Msg::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    assert!(!app.text_selection_is_active());
    assert_eq!(app.current_view, ViewMode::GuidedReview, "Esc only let the selection go");

    drag(&mut app, (x, y), (x + 9, y));
    let before = buffer_to_string(&render_app(&mut app, &backend));
    app.update(Msg::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
    assert!(!app.text_selection_is_active());
    let after = buffer_to_string(&render_app(&mut app, &backend));
    assert_ne!(after, before, "space still went on to the next step");
}

/// `app` at the test size, drawn once.
fn drawn(app: &mut App) -> (TestBackend, Buffer) {
    let backend = test_backend(WIDTH, HEIGHT);
    app.update(Msg::TerminalResized { width: WIDTH, height: HEIGHT });
    let buffer = render_app(app, &backend);
    (backend, buffer)
}

/// The Post to GitHub dialog's comment text copies across its wrapped lines. Breaks if the dialog
/// stops publishing the pane, or the review's diff under it takes the press instead.
#[test]
fn a_drag_over_the_post_dialog_copies_the_comment() {
    let mut app = seeded_app("nord", FixtureScenario::GuidedReviewPullRequestPost).unwrap();
    let (backend, buffer) = drawn(&mut app);
    let from = cell_of(&buffer, "An unknown category");
    let (x, y) = cell_of(&buffer, "422, and older");
    drag(&mut app, from, (x + 4, y));
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    let copied = "An unknown category now fails the whole webhook with a\n422,";
    assert_eq!(app.outbox.copy.as_deref(), Some(copied));
}

/// The review's diff, dimmed under the dialog, takes no selection: a press there selects nothing.
#[test]
fn the_review_under_a_dialog_is_not_selectable() {
    let mut app = seeded_app("nord", FixtureScenario::GuidedReviewPullRequestPost).unwrap();
    let (_backend, buffer) = drawn(&mut app);
    let (x, y) = cell_of(&buffer, "pub category: Category");
    drag(&mut app, (x, y), (x + 8, y));
    assert!(!app.text_selection_is_active());
}

/// The `/pr` card's description is selectable: a double-click takes a word, a right-click on it
/// offers Copy.
#[test]
fn a_word_in_the_pull_request_card_copies_from_its_menu() {
    let mut app = seeded_app("nord", FixtureScenario::ChatIdle).unwrap();
    luxe_tui::fixture::seed_github(&mut app, "pr");
    let (backend, buffer) = drawn(&mut app);
    let (x, y) = cell_of(&buffer, "subscriber whatever");
    let now = std::time::Instant::now();
    click_cell(&mut app, x + 2, y, now);
    click_cell(&mut app, x + 2, y, now);
    render_app(&mut app, &backend);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Right), (x + 2, y));
    assert_eq!(menu_labels(&app), ["Copy", "Clear the selection"]);
    app.update(Msg::ChooseMenuItem(0));
    assert_eq!(app.outbox.copy.as_deref(), Some("subscriber"));
}

/// A pull request's description, opened over the review, copies a line at a triple-click.
#[test]
fn a_line_of_the_pull_request_description_copies() {
    let mut app = seeded_app("nord", FixtureScenario::GuidedReviewPullRequest).unwrap();
    let step = luxe_tui::app::DescriptionStep::Toggle;
    app.update(Msg::GuidedReviewDescription(step));
    let (backend, buffer) = drawn(&mut app);
    let branches = "copilot/category-enum → main";
    let (x, y) = cell_of(&buffer, branches);
    let now = std::time::Instant::now();
    for _ in 0..3 {
        click_cell(&mut app, x + 1, y, now);
    }
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    assert_eq!(app.outbox.copy.as_deref(), Some(branches));
}

/// The card's title copies too, from the head above its tabs.
#[test]
fn the_pull_request_title_is_selectable() {
    let mut app = seeded_app("nord", FixtureScenario::ChatIdle).unwrap();
    luxe_tui::fixture::seed_github(&mut app, "pr");
    let (backend, buffer) = drawn(&mut app);
    let title = "#142 Route digests by category";
    let (x, y) = cell_of(&buffer, title);
    drag(&mut app, (x, y), (x + title.len() as u16, y));
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    assert_eq!(app.outbox.copy.as_deref(), Some(title));
}

/// The guide's prose is selectable too.
#[test]
fn a_double_click_in_the_guide_selects_a_word() {
    let (mut app, backend, buffer) = review();
    let row =
        (0..HEIGHT).find(|&y| row_text(&buffer, y, 46).contains("dispatcher")).expect("prose");
    let x = column_of(&row_text(&buffer, row, 46), "dispatcher");
    let now = std::time::Instant::now();
    click_cell(&mut app, x + 1, row, now);
    click_cell(&mut app, x + 1, row, now);
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    assert_eq!(app.outbox.copy.as_deref(), Some("dispatcher"));
}

/// Setup's font setting can be dragged over and copied, since it's a line to paste into a
/// terminal's config. Breaks if the Icons step stops marking its status for the configuration
/// surface to publish.
#[test]
fn the_font_setting_in_setup_copies() {
    let backend = test_backend(WIDTH, HEIGHT);
    let mut app = seeded_app("nord", FixtureScenario::Setup).expect("the setup fixture");
    app.update(Msg::TerminalResized { width: WIDTH, height: HEIGHT });
    app.update(Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    let font = luxe_core::font_setup::InstalledFont { folder: "/fonts".into(), files: vec![] };
    app.update(Msg::FontInstalled(Ok(font)));
    let buffer = render_app(&mut app, &backend);
    let setting = luxe_core::font_setup::terminal_hint(&|name| std::env::var(name).ok()).setting;
    let (column, row) = cell_of(&buffer, &setting);
    drag(&mut app, (column, row), (column + setting.chars().count() as u16, row));
    render_app(&mut app, &backend);
    press_copy(&mut app, &backend);
    assert_eq!(app.outbox.copy.as_deref(), Some(setting.as_str()));
}
