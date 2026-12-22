use crate::app::{App, ViewMode};
use luxe_core::config::Config;
use luxe_core::guided_review::ReviewTarget;
use luxe_core::keymap::KeyMap;

fn launched(open: impl FnOnce(&mut App)) -> App {
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    // The engine's end stays open for the test's length, so a send is never refused
    std::mem::forget(rx);
    let mut app = App::new(tx, KeyMap::defaults(), Config::default());
    open(&mut app);
    app
}

/// Closes the review or the GitHub panel the way the reader's close key does: the view goes away
/// and the close is noted. Assigning the fields alone is what a hand-off looks like.
fn close_as_reader(app: &mut App, view: ViewMode, github: bool) {
    app.current_view = view;
    if github {
        app.overlays.github = None;
    }
    app.note_launch_view_closed_by_reader();
}

/// A review launch waits through the capture: the review isn't on screen yet, and quitting then
/// would leave before the reader saw anything. Breaks if the check fires before the view has been
/// shown.
#[test]
fn a_review_launch_stays_while_its_capture_is_built() {
    let mut app = launched(|app| app.open_review_on_launch(ReviewTarget::WorkingTree));
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit);
    assert_ne!(app.current_view, ViewMode::GuidedReview);
}

/// Once the review has been on screen, leaving it leaves luxe. Breaks if the view's closing isn't
/// noticed, which would drop the reader into an empty conversation they never asked for.
#[test]
fn a_review_launch_quits_when_the_review_closes() {
    let mut app = launched(|app| app.open_review_on_launch(ReviewTarget::WorkingTree));
    app.current_view = ViewMode::GuidedReview;
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit, "open, so it stays");

    close_as_reader(&mut app, ViewMode::Chat, false);
    app.quit_if_launch_view_closed();
    assert!(app.should_quit);
}

/// The GitHub view is open from the first frame, and closing it leaves.
#[test]
fn a_github_launch_quits_when_the_view_closes() {
    let mut app = launched(App::open_github_on_launch);
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit, "open, so it stays");

    close_as_reader(&mut app, ViewMode::Chat, true);
    app.quit_if_launch_view_closed();
    assert!(app.should_quit);
}

/// A GitHub launch watches the GitHub view and a review launch watches the review, so the other
/// view closing doesn't end it. Each half shows its own view first, then closes the other one,
/// then closes its own. Breaks if the two are merged into one "a view is open" check, which would
/// quit at the first close or never at the last.
#[test]
fn each_launch_watches_only_its_own_view() {
    let mut app = launched(App::open_github_on_launch);
    app.quit_if_launch_view_closed();
    app.current_view = ViewMode::GuidedReview;
    app.quit_if_launch_view_closed();
    close_as_reader(&mut app, ViewMode::Chat, false);
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit, "a review opening and closing says nothing about the GitHub view");
    close_as_reader(&mut app, ViewMode::Chat, true);
    app.quit_if_launch_view_closed();
    assert!(app.should_quit, "the GitHub view closing is what ends a GitHub launch");

    let mut app = launched(|app| app.open_review_on_launch(ReviewTarget::WorkingTree));
    app.current_view = ViewMode::GuidedReview;
    app.quit_if_launch_view_closed();
    app.overlays.github = Some(crate::github_panel::GithubPanel::new(&[]));
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit, "the GitHub view opening says nothing about the review");
    close_as_reader(&mut app, ViewMode::Chat, false);
    app.quit_if_launch_view_closed();
    assert!(app.should_quit, "the review closing ends a review launch, GitHub view open or not");
}

/// An ordinary launch never quits on its own, whatever is or isn't open.
#[test]
fn an_ordinary_launch_never_quits_for_a_closed_view() {
    let mut app = launched(|_| {});
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit);
}
