use super::*;
use luxe_core::tool_progress::ToolProgress;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

fn sink(text: &str) -> Sink {
    let mut capture = Capture::default();
    capture.push(text.as_bytes());
    Arc::new(Mutex::new(capture))
}

/// What a card shows is the end of the output, since that is where a command has got to.
///
/// Breaks if the head is kept instead (a long build would show its first lines forever), the cut
/// splits a character, or the cut is silent.
#[test]
fn what_is_shown_is_the_end_of_the_output() {
    let long = format!("{}end\n", "é".repeat(LIVE_TAIL_BYTES));
    let shown = live_text(&sink(&long), &sink(""));
    assert!(shown.ends_with("end\n".trim_end()), "{shown:?}");
    assert!(shown.starts_with("… "), "a cut says so: {shown:?}");
    assert!(shown.len() <= LIVE_TAIL_BYTES + 64, "bounded: {}", shown.len());
    assert!(!shown.contains('\u{fffd}'), "no split character");
    assert_eq!(live_text(&sink("a\nb\n"), &sink("")), "a\nb", "short output is whole");
}

/// Both streams show, since a build's progress is on stderr and its result on stdout.
///
/// Breaks if only stdout is shown.
#[test]
fn both_streams_show() {
    assert_eq!(live_text(&sink("out\n"), &sink("err\n")), "out\n\nerr");
    assert_eq!(live_text(&sink(""), &sink("")), "");
}

/// Dropping the ticker ends its task, which lets go of the captures it was reading.
///
/// A task left polling after its call ends costs a wakeup every interval for the life of the
/// process, and the dedupe in `start` hides it from any test that only watches the events. Breaks
/// if `Drop` stops aborting.
#[tokio::test]
async fn a_dropped_ticker_lets_go_of_the_captures() {
    let (tx, _rx) = mpsc::channel(4);
    let (stdout, stderr) = (sink("a"), sink("b"));
    let watch = Arc::downgrade(&stdout);
    let ticker = start(
        ToolProgress::new("c1", tx),
        stdout.clone(),
        stderr.clone(),
        Duration::from_millis(10),
    );
    drop(stdout);
    drop(stderr);
    assert!(watch.upgrade().is_some(), "the running ticker still holds the capture");
    drop(ticker);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(watch.upgrade().is_none(), "the dropped ticker's task was aborted");
}

/// Tests that run a real `sh` command, which Windows has no equivalent of here.
#[cfg(unix)]
mod running_commands {
    use super::super::super::{run_captured, run_with_interval, Outcome};
    use super::*;
    use luxe_core::event::Event;
    use luxe_core::tool_progress::scope;

    /// A real command's output arrives as it runs, not once at the end, and stops when it ends.
    ///
    /// Breaks if nothing is reported until exit, the same text is reported twice, or reporting goes on
    /// after the ticker is dropped.
    #[tokio::test]
    async fn a_running_command_reports_as_it_goes_and_stops_at_the_end() {
        let (tx, mut rx) = mpsc::channel(32);
        let progress = ToolProgress::new("c1", tx);
        let command = "echo first; sleep 0.4; echo second; sleep 0.4";
        let dir = std::env::temp_dir();
        let outcome = scope(progress, async {
            run_with_interval(command, &dir, Duration::from_secs(10), Duration::from_millis(100))
                .await
        })
        .await;
        assert!(matches!(outcome, Ok(Outcome::Finished(_))));
        let mut seen = Vec::new();
        while let Ok(Event::ToolProgress { call_id, chunk }) = rx.try_recv() {
            assert_eq!(call_id, "c1");
            seen.push(chunk);
        }
        assert!(seen.iter().any(|chunk| chunk == "first"), "{seen:?}");
        assert!(seen.iter().any(|chunk| chunk == "first\nsecond"), "{seen:?}");
        assert!(seen.windows(2).all(|pair| pair[0] != pair[1]), "no repeats: {seen:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rx.try_recv().is_err(), "nothing is reported after the call ends");
    }

    /// With no reporter in scope the command runs as it always did and reports nothing.
    ///
    /// Breaks if the ticker starts for every run.
    #[tokio::test]
    async fn a_run_with_no_reporter_starts_no_ticker() {
        let dir = std::env::temp_dir();
        let outcome = run_captured("echo hi", &dir, Duration::from_secs(10)).await;
        assert!(matches!(outcome, Ok(Outcome::Finished(captured)) if captured.stdout == "hi\n"));
    }

    /// A command that prints a line every few milliseconds for about a second.
    const NOISY: &str = "i=0; while [ $i -lt 100 ]; do echo line $i; i=$((i+1)); sleep 0.01; done";

    /// How many reports a noisy command produces through `run`, and how long it ran.
    ///
    /// The channel is far bigger than the command could fill, so a ticker that reported too often
    /// can't hide behind dropped reports.
    async fn reports_from_a_noisy_command<F, Fut>(run: F) -> (usize, Duration)
    where
        F: FnOnce(std::path::PathBuf) -> Fut,
        Fut: std::future::Future<Output = std::io::Result<Outcome>>,
    {
        let (tx, mut rx) = mpsc::channel(4096);
        let dir = std::env::temp_dir();
        let started = std::time::Instant::now();
        let outcome = scope(ToolProgress::new("c1", tx), run(dir)).await;
        let took = started.elapsed();
        assert!(matches!(outcome, Ok(Outcome::Finished(_))));
        let mut reports = 0;
        while let Ok(Event::ToolProgress { .. }) = rx.try_recv() {
            reports += 1;
        }
        (reports, took)
    }

    /// A noisy command costs at most one report per interval, not one per line.
    ///
    /// A hundred lines arrive over about a second. At a 100 ms interval that is around ten reports
    /// (the bound allows twice that for a slow machine). Breaks if the interval drops toward zero,
    /// or a report is sent per chunk read: either gives dozens to a hundred.
    #[tokio::test]
    async fn a_noisy_command_is_reported_once_per_interval_not_once_per_line() {
        let interval = Duration::from_millis(100);
        let (reports, took) = reports_from_a_noisy_command(|dir| async move {
            run_with_interval(NOISY, &dir, Duration::from_secs(30), interval).await
        })
        .await;
        let most = (took.as_millis() / interval.as_millis()) as usize + 2;
        assert!(reports >= 3, "it still streams: {reports} reports in {took:?}");
        assert!(reports <= most, "{reports} reports in {took:?} at {interval:?}, at most {most}");
    }

    /// The interval a real run uses is the one that bounds it: `bash` and `test` call
    /// `run_captured`, which has no interval argument.
    ///
    /// Breaks if `LIVE_INTERVAL` is lowered toward zero: a hundred lines would come back as dozens
    /// of reports, where half a second allows about two a second. Judged as a rate, since the
    /// command's hundred `sleep`s take a second here and six on a slow macOS runner.
    #[tokio::test]
    async fn the_default_interval_keeps_a_noisy_command_to_a_few_reports() {
        let (reports, took) = reports_from_a_noisy_command(|dir| async move {
            run_captured(NOISY, &dir, Duration::from_secs(30)).await
        })
        .await;
        let most = (took.as_millis() / LIVE_INTERVAL.as_millis()) as usize + 2;
        // The output grows for a second, so a card that is looked at every half second changes
        // at least once after the first look
        assert!(reports >= 2, "the card keeps up with the output: {reports} in {took:?}");
        assert!(reports <= most, "{reports} reports in {took:?}, at most {most}");
        // Less the first and last report, which come however short the run
        let per_second = reports.saturating_sub(2) as f64 / took.as_secs_f64();
        assert!(per_second <= 3.0, "a card is rewritten {per_second:.1} times a second");
    }
}
