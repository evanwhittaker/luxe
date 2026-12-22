//! Progress streaming — which front-ends' engines report a running tool's output.

use super::*;

/// A front-end that asks for live output gets a registry that streams it.
///
/// Breaks if the request is dropped on the way to the registry (the agent panel would show
/// nothing until a command ended).
#[test]
fn a_front_end_that_asks_gets_a_streaming_registry() {
    let registry = with_progress_streaming(luxe_core::ToolRegistry::new(), true);
    assert!(registry.streams_progress());
}

/// Every other front-end's registry stays quiet, so the TUI, `--headless`, `--rpc` and the phone
/// see no new events.
///
/// Breaks if streaming is on unless refused (those front-ends would redraw cards per report).
#[test]
fn a_front_end_that_does_not_ask_gets_a_quiet_registry() {
    let registry = with_progress_streaming(luxe_core::ToolRegistry::new(), false);
    assert!(!registry.streams_progress());
}

/// Tests that build a whole engine and run a `sh` command through it, which Windows has no
/// equivalent of here.
#[cfg(unix)]
mod whole_engine {
    use super::*;
    use crate::engine_setup::test_model;

    /// The progress of one `bash` turn on an engine `build_engine_for` builds with `stream`.
    fn progress_from_a_built_engine(stream: bool) -> Vec<luxe_core::event::Event> {
        test_model::in_isolation(|root, port| async move {
            let settings = test_model::settings_for(&root, port);
            let ask = luxe_core::permission::AskResolution::AutoAllow;
            let front_end = FrontEnd { stream_progress: stream, ..FrontEnd::default() };
            let built = build_engine_for(&settings, HookRegistry::new(), ask, front_end).await;
            test_model::progress_of_a_turn(built.unwrap()).await
        })
    }

    /// The progress of one `bash` turn on an engine `build_engine`, the plain builder, builds.
    fn progress_from_the_plain_builder() -> Vec<luxe_core::event::Event> {
        test_model::in_isolation(|root, port| async move {
            let settings = test_model::settings_for(&root, port);
            let ask = luxe_core::permission::AskResolution::AutoAllow;
            let built = build_engine(&settings, HookRegistry::new(), ask).await;
            test_model::progress_of_a_turn(built.unwrap()).await
        })
    }

    /// An engine built with the flag reports a running `bash`'s output, under the model's call id.
    ///
    /// Breaks if `build_engine_for` stops passing the flag on, whoever calls it.
    #[test]
    fn an_engine_built_with_the_flag_reports_a_running_commands_output() {
        let progress = progress_from_a_built_engine(true);
        assert_eq!(test_model::chunks_of(&progress), [("call_bash", "streamed")]);
    }

    /// An engine built without it reports nothing, though the command ran.
    ///
    /// Breaks if streaming is on for every engine.
    #[test]
    fn an_engine_built_without_the_flag_reports_nothing() {
        assert!(progress_from_a_built_engine(false).is_empty());
    }

    /// The plain builder, which the TUI, `--headless`, `--rpc` and the loop start engines with,
    /// reports nothing.
    ///
    /// Breaks if `build_engine` starts asking for streaming, which would redraw those front-ends'
    /// cards on every report.
    #[test]
    fn the_plain_builder_reports_nothing() {
        assert!(progress_from_the_plain_builder().is_empty());
    }
}
