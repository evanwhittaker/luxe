use crate::app::App;
use crate::fixture::{seed_github, seeded_app, FixtureScenario};
use crate::github_detail::DetailTab;
use crate::mention_flyout::MentionTab;
use crate::mouse::{MouseTarget, OverlayList, TabStrip};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{backend::TestBackend, buffer::Buffer, layout::Rect, Terminal};

fn chat() -> App {
    seeded_app("nord", FixtureScenario::ChatIdle).expect("a seeded app")
}

/// Draws a frame so the tabs publish their regions, and hands back what it drew.
fn draw(app: &mut App) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).expect("a terminal");
    terminal.draw(|frame| crate::view::render(frame, app)).expect("a frame");
    terminal.backend().buffer().clone()
}

/// The region of tab `index` in `strip`, as the last frame published it.
fn tab_region(app: &App, strip: TabStrip, index: usize) -> Rect {
    let wanted = MouseTarget::Tab { strip, index };
    let hit = app.hit.borrow();
    let found = hit.clicks().find(|(_, target)| **target == wanted).map(|(rect, _)| rect);
    found.unwrap_or_else(|| panic!("no region for {wanted:?}"))
}

/// The text drawn across `rect`.
fn text_in(buffer: &Buffer, rect: Rect) -> String {
    (rect.x..rect.right()).map(|x| buffer[(x, rect.y)].symbol()).collect()
}

/// Presses and releases the left button on `rect`'s middle cell, the way the event loop does.
fn click(app: &mut App, rect: Rect) {
    let (column, row) = (rect.x + rect.width / 2, rect.y);
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        let event = MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        if let crate::main_loop::RouteAction::Msg(message) =
            crate::main_loop::route_mouse(app, &event)
        {
            app.update(*message);
        }
    }
}

#[test]
fn a_click_on_a_github_section_tab_opens_it() {
    let mut app = chat();
    seed_github(&mut app, "github");
    if let Some(panel) = app.overlays.github.as_mut() {
        panel.selected = 1;
    }
    let buffer = draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubSections, 3);
    assert!(text_in(&buffer, region).contains("Pull requests"), "the region is over its label");

    click(&mut app, region);
    let panel = app.overlays.github.as_ref().expect("still open");
    assert_eq!((panel.section, panel.selected), (3, 0), "opened at the top, as Tab does");
}

#[test]
fn a_click_on_the_open_section_tab_keeps_the_place() {
    let mut app = chat();
    seed_github(&mut app, "github");
    if let Some(panel) = app.overlays.github.as_mut() {
        panel.selected = 1;
    }
    draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubSections, 1);
    click(&mut app, region);
    let panel = app.overlays.github.as_ref().expect("still open");
    assert_eq!((panel.section, panel.selected), (1, 1));
}

#[test]
fn a_click_on_a_detail_tab_opens_it_and_moves_the_keys_there() {
    let mut app = chat();
    seed_github(&mut app, "github");
    let buffer = draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubDetail, 1);
    assert!(text_in(&buffer, region).contains("Conversation"), "the region is over its label");

    click(&mut app, region);
    let panel = app.overlays.github.as_ref().expect("still open");
    assert_eq!(panel.detail().map(|detail| detail.tab), Some(DetailTab::Conversation));
    assert_eq!(panel.focus, crate::github_panel::Focus::Detail);
}

#[test]
fn a_click_on_the_pr_card_tab_opens_it() {
    let mut app = chat();
    seed_github(&mut app, "pr");
    draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubDetail, 1);
    click(&mut app, region);
    let tab = match app.overlays.pull_request_card.as_ref().map(|card| &card.state) {
        Some(crate::github_detail::CardState::Ready(detail)) => detail.tab,
        other => panic!("the card is not ready: {other:?}"),
    };
    assert_eq!(tab, DetailTab::Conversation);
}

/// The card's detail, `Debug`-printed: its tab and any dialog open over it.
fn card_detail(app: &App) -> String {
    match app.overlays.pull_request_card.as_ref().map(|card| &card.state) {
        Some(crate::github_detail::CardState::Ready(detail)) => {
            format!("{:?} {:?}", detail.tab, detail.merging)
        }
        other => panic!("the card is not ready: {other:?}"),
    }
}

#[test]
fn a_detail_under_a_dialog_takes_no_tab_click() {
    let mut app = chat();
    seed_github(&mut app, "pr-merge");
    let before = card_detail(&app);
    // A dialog draws over the detail without taking its regions away, so the click still lands.
    // Replayed as Tab, it would reach the dialog and switch its merge method.
    draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubDetail, 1);
    click(&mut app, region);
    assert_eq!(card_detail(&app), before, "the dialog and the tab under it are left alone");
}

/// The Post to GitHub dialog, prepared and ready to post as a comment.
fn github_post() -> App {
    let mut app =
        seeded_app("nord", FixtureScenario::GuidedReviewPullRequestPost).expect("a post fixture");
    let post = app.guided_review_workspace.github_post.as_mut().expect("open");
    post.verdict = luxe_core::github::ReviewEvent::Comment;
    app
}

fn verdict(app: &App) -> luxe_core::github::ReviewEvent {
    app.guided_review_workspace.github_post.as_ref().expect("still open").verdict
}

/// Draws a frame, then clicks verdict tab `index` where it was drawn.
fn click_verdict(app: &mut App, index: usize) {
    draw(app);
    let region = tab_region(app, TabStrip::GithubVerdict, index);
    click(app, region);
}

/// Each verdict tab picks its own verdict, and clicking back to Comment works too. Breaks if the
/// dialog stops publishing the tabs, or a click steps the verdict instead of picking the one
/// clicked: Request changes is two steps from Comment, so a step lands on Approve.
#[test]
fn a_click_on_a_verdict_tab_picks_that_verdict() {
    use luxe_core::github::ReviewEvent;
    let mut app = github_post();
    let buffer = draw(&mut app);
    let strip = TabStrip::GithubVerdict;
    let region = tab_region(&app, strip, 2);
    assert!(text_in(&buffer, region).contains("Request changes"), "the region is over its label");

    click(&mut app, region);
    assert_eq!(verdict(&app), ReviewEvent::RequestChanges);
    click_verdict(&mut app, 1);
    assert_eq!(verdict(&app), ReviewEvent::Approve);
    click_verdict(&mut app, 0);
    assert_eq!(verdict(&app), ReviewEvent::Comment);
}

/// On the reader's own pull request only Comment is on offer, so a click on Approve leaves the
/// verdict alone and says why, the way Tab does.
#[test]
fn a_click_on_a_verdict_github_refuses_says_why() {
    use luxe_core::github::ReviewEvent;
    let mut app = github_post();
    let post = app.guided_review_workspace.github_post.as_mut().expect("open");
    post.prepared.as_mut().expect("prepared").own_pull_request = true;
    click_verdict(&mut app, 1);
    assert_eq!(verdict(&app), ReviewEvent::Comment);
    let toast = app.status.toast.as_ref().map(|(text, _)| text.as_str()).unwrap_or_default();
    assert!(toast.contains("your own pull request"), "{toast}");
}

/// A post on its way holds its verdict against a click, as it does against Tab.
#[test]
fn a_verdict_tab_click_waits_out_a_post_in_flight() {
    let mut app = github_post();
    draw(&mut app);
    let region = tab_region(&app, TabStrip::GithubVerdict, 1);
    app.guided_review_workspace.github_post.as_mut().expect("open").posting = true;
    click(&mut app, region);
    assert_eq!(verdict(&app), luxe_core::github::ReviewEvent::Comment);
}

#[test]
fn a_click_on_a_mention_tab_opens_it_and_lists_what_it_needs() {
    let mut app = chat();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    app.engine_tx = tx;
    let provider = app.file_provider.clone();
    let root = std::path::PathBuf::from("/work");
    app.overlays.mention =
        Some(crate::mention_flyout::MentionFlyoutState::new(provider, root, &[], Vec::new(), &[]));
    let buffer = draw(&mut app);
    let strip = TabStrip::Picker(OverlayList::Mention);
    let region = tab_region(&app, strip, 2);
    assert!(text_in(&buffer, region).contains("GitHub"), "the region is over its label");

    click(&mut app, region);
    let mention = app.overlays.mention.as_ref().expect("still open");
    assert_eq!(*mention.tab(), MentionTab::GitHub);
    let asked = rx.try_recv().expect("the tab asked for its rows");
    assert!(matches!(asked, luxe_core::Action::ListGithub { .. }), "{asked:?}");
}
