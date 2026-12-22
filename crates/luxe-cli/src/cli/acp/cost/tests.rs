use luxe_core::provider::{PlanUsage, PlanWindow};
use luxe_core::usage::{SessionUsage, UsageSource, UsageTotals};

use super::*;

fn plan(credits: Option<f64>) -> Event {
    Event::PlanUsage(PlanUsage {
        plan: Some("plus".into()),
        primary: Some(PlanWindow {
            used_percent: 12.0,
            window_minutes: 10_080,
            resets_in_secs: Some(3 * 86_400 + 4 * 3_600),
        }),
        secondary: None,
        credits_balance: credits,
    })
}

fn spent() -> Event {
    let totals = UsageTotals { calls: 2, cost_usd: 0.25, ..UsageTotals::default() };
    Event::SessionUsage(SessionUsage::single(UsageSource::default(), totals))
}

/// A session that reported nothing says so, as the terminal does.
#[test]
fn nothing_reported_reads_as_no_calls() {
    assert_eq!(CostFigures::default().report(), "No provider calls yet this session.");
}

/// A plan's allowance follows the spend, then its credits, in the terminal's words. Breaks if the
/// plan event is dropped or the report stops going through the terminal's renderer.
#[test]
fn a_plan_adds_its_allowance_and_credits() {
    let mut figures = CostFigures::default();
    figures.observe(&spent());
    figures.observe(&plan(Some(4.5)));
    let report = figures.report();
    assert!(report.starts_with("Session cost\n  total        $0.25   over 2 calls"), "{report}");
    assert!(
        report.ends_with(
            "\n\nallowance     plus · 12% of weekly (resets in 3d 4h)\n\
             credits       $4.50 available once the plan is spent"
        ),
        "{report}"
    );
}

/// A plan with no credits has no credits line.
#[test]
fn a_plan_without_credits_has_no_credits_line() {
    let mut figures = CostFigures::default();
    figures.observe(&spent());
    figures.observe(&plan(None));
    assert!(!figures.report().contains("credits"));
}

/// Events that report neither figure change nothing.
#[test]
fn other_events_change_nothing() {
    let mut figures = CostFigures::default();
    figures.observe(&Event::TurnStarted);
    assert_eq!(figures.report(), "No provider calls yet this session.");
}
