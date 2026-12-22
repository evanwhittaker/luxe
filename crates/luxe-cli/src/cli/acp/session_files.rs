//! Session files — whole-session tests of an editor that holds the files.
//!
//! A real engine runs the real `read`, `edit` and `write` tools, scripted by a provider that
//! makes the calls, behind the real server and translator on a pair of pipes. The test plays the
//! editor, so what is asserted is what Zed would see and be asked for.

#[cfg(test)]
mod tests;
