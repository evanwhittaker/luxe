use crate::app::{App, Msg, ViewMode};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use luxe_core::config::Config;
use luxe_core::github::{ListItem, ListedSection, PullRequestState};
use luxe_core::keymap::KeyMap;

/// A GitHub launch whose panel holds one pull request and one issue, with the engine kept alive.
fn github_launch() -> (App, tokio::sync::mpsc::Receiver<luxe_core::Action>) {
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    let mut app = App::new(tx, KeyMap::defaults(), Config::default());
    app.open_github_on_launch();
    let row = |pull_request: bool, number: u64| ListItem {
        pull_request,
        number,
        title: "row".into(),
        url: format!("https://github.com/acme/app/pull/{number}"),
        repository: "acme/app".into(),
        author: "mara".into(),
        draft: false,
        updated_at: String::new(),
        state: PullRequestState::Open,
        facts: None,
    };
    let section = ListedSection {
        name: "Mine".into(),
        items: vec![row(true, 12), row(false, 7)],
        error: None,
        total: None,
        next: None,
        query: None,
    };
    let panel = app.overlays.github.as_mut().expect("the launch opened the panel");
    panel.repository = Some("acme/app".into());
    panel.sections = Some(vec![section]);
    (app, rx)
}

fn press(app: &mut App, code: KeyCode) {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

/// What `collect_exit` does after each input: check whether the launch's view has been closed.
fn settle(app: &mut App) {
    app.quit_if_launch_view_closed();
}

/// Esc in the panel is the reader closing the view, which is what a GitHub launch waits for.
/// Breaks if the reader's own close stops ending the launch.
#[test]
fn closing_the_github_view_with_esc_leaves() {
    let (mut app, _rx) = github_launch();
    settle(&mut app);
    press(&mut app, KeyCode::Esc);
    settle(&mut app);
    assert!(app.should_quit);
}

/// Enter on a pull request closes the panel to start a review of it. That is the view handing
/// the reader on, so luxe has to stay open on the review. Breaks if "the panel is gone" is
/// treated as "the reader closed it".
#[test]
fn reviewing_a_pull_request_from_the_github_view_stays_open() {
    let (mut app, _rx) = github_launch();
    settle(&mut app);
    press(&mut app, KeyCode::Enter);
    assert!(app.overlays.github.is_none(), "the panel handed over");
    settle(&mut app);
    assert!(!app.should_quit, "the review it started is the point");
}

/// Taking up an issue, referring to a row and resuming a session each close the panel for
/// somewhere else. Each is its own key, so each is its own case.
#[test]
fn every_other_way_out_of_the_github_view_stays_open() {
    let ways =
        [("refer", vec![KeyCode::Char('c')]), ("issue", vec![KeyCode::Down, KeyCode::Enter])];
    for (name, keys) in ways {
        let (mut app, _rx) = github_launch();
        settle(&mut app);
        for key in keys {
            press(&mut app, key);
        }
        assert!(app.overlays.github.is_none(), "{name}: the panel handed over");
        settle(&mut app);
        assert!(!app.should_quit, "{name}: luxe stays for what it was handed to");
    }
}

/// A hand-off ends the launch for good: a later close of the same view is an ordinary close. Breaks
/// if the launch keeps watching after the reader was handed on, which would quit under them later.
#[test]
fn a_hand_off_ends_the_launch_for_good() {
    let (mut app, _rx) = github_launch();
    settle(&mut app);
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    app.overlays.github = Some(crate::github_panel::GithubPanel::new(&[]));
    settle(&mut app);
    press(&mut app, KeyCode::Esc);
    settle(&mut app);
    assert!(!app.should_quit, "the launch was over when the reader was handed on");
}

/// A close key can be pressed while the view is still open (it closed a help card or a search
/// first). That note is stale by the time the view later goes away through a hand-off, and has to
/// be dropped, or the hand-off would be taken for a close.
#[test]
fn a_close_that_left_the_view_open_does_not_outlive_it() {
    let (mut app, _rx) = github_launch();
    settle(&mut app);
    app.note_launch_view_closed_by_reader();
    settle(&mut app);
    assert!(app.overlays.github.is_some(), "the view stayed open");
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    assert!(app.overlays.github.is_none(), "then it handed the reader on");
    assert!(!app.should_quit, "the earlier close key was spent on something else");
}

fn review_launch() -> (App, tokio::sync::mpsc::Receiver<luxe_core::Action>) {
    let (mut app, rx) = crate::fixture::seeded_session(
        "nord",
        crate::fixture::FixtureScenario::GuidedReviewFindings,
    )
    .expect("fixture app");
    app.review.launch_only = Some(super::LaunchOnly::new(super::LaunchView::Review));
    (app, rx)
}

/// The review's own close, from any of its routes, is the reader leaving. Breaks if a close stops
/// ending a review launch.
#[test]
fn closing_the_review_leaves() {
    let (mut app, _rx) = review_launch();
    app.current_view = ViewMode::GuidedReview;
    settle(&mut app);
    app.update(Msg::ExitGuidedReview);
    settle(&mut app);
    assert!(app.should_quit);
}

/// Sending the findings to the agent steps out of the review to watch the turn. That is a
/// hand-off: quitting would drop the turn that was just started. Breaks if leaving the review for
/// any reason counts as the reader closing it.
#[test]
fn sending_findings_to_the_agent_stays_open() {
    let (mut app, mut rx) = review_launch();
    app.current_view = ViewMode::GuidedReview;
    settle(&mut app);
    app.update(Msg::GuidedReviewOpenSendPreview);
    app.update(Msg::GuidedReviewConfirmSend);
    assert!(rx.try_recv().is_ok(), "the findings went to the engine");
    assert_eq!(app.current_view, ViewMode::Chat, "the send left the review");
    settle(&mut app);
    assert!(!app.should_quit, "the turn it started is what the reader is watching");
}
