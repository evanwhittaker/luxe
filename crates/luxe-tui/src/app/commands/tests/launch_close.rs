//! Launch close — the keymap and palette routes out of a review count as the reader closing it.

use super::*;
use luxe_core::guided_review::ReviewTarget;

/// A review launch, with the review on screen and the engine kept alive.
fn shown_review_launch() -> App {
    let (mut app, engine_rx) =
        crate::fixture::seeded_session("nord", FixtureScenario::GuidedReviewFindings)
            .expect("review fixture");
    // The capture request needs a live engine end, which this test never reads
    std::mem::forget(engine_rx);
    app.open_review_on_launch(ReviewTarget::WorkingTree);
    app.current_view = crate::app::ViewMode::GuidedReview;
    app.quit_if_launch_view_closed();
    assert!(!app.should_quit, "open, so it stays");
    app
}

/// `ReviewExit` and `ReviewReturnChat` are how a bound key or the palette leaves a review, and
/// each is the reader closing it. Each is its own case. Breaks if either stops noting the close,
/// which would leave a `luxe review` open on an empty conversation.
#[test]
fn leaving_a_review_by_keymap_or_palette_ends_a_review_launch() {
    for action in [UiAction::ReviewExit, UiAction::ReviewReturnChat] {
        let mut app = shown_review_launch();
        assert!(dispatch_action(&mut app, action), "{action:?} was taken");
        app.quit_if_launch_view_closed();
        assert!(app.should_quit, "{action:?} leaves luxe");
    }
}
