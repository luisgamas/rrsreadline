//! End-to-end check for the Bash/Readline adapter.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use common::{DEFAULT_TIMEOUT, ShellOptions, ShellSession, shell_single_quote};
use std::process::Command;

/// Starts Bash with `history` in `~/.bash_history` and runs `prelude`
/// followed by the rrsreadline integration.
fn start_bash(history: &str, config: Option<&str>, prelude: &str) -> ShellSession {
    let mut options = ShellOptions::bash()
        .history(".bash_history", history)
        .file("rrsreadline_tab_target", "");
    if let Some(config) = config {
        options = options.config(config);
    }
    let mut session = options.spawn();
    let binary = env!("CARGO_BIN_EXE_rrsreadline");
    let setup = format!(
        "{prelude}eval \"$({} init bash)\"\n",
        shell_single_quote(binary)
    );
    session.run_setup(&setup, DEFAULT_TIMEOUT);
    session
}

#[test]
fn bash_can_render_navigate_and_keep_a_suggestion_selected() {
    if !supports_writable_readline_line() {
        eprintln!("skipping Bash integration test: Bash 4+ is required");
        return;
    }
    let history = "echo RRS_BASH_STATUS\necho RRS_BASH_BRANCH\necho RRS_BASH_LOG\n";
    let mut session = start_bash(history, None, "");

    session.send(b"echo");
    session.wait_until("suggestions after typing echo", DEFAULT_TIMEOUT, |text| {
        text.contains("echo RRS_BASH_LOG")
            && text.contains("echo RRS_BASH_BRANCH")
            && text.contains("echo RRS_BASH_STATUS")
    });
    session.settle();

    session.clear();
    session.send(b"\x1b[B");
    let selected_marker =
        |text: &str| text.contains("❯ echo RRS_BASH_LOG") && text.ends_with("echo RRS_BASH_LOG");
    session.wait_until(
        "Down to select and fill the newest suggestion",
        DEFAULT_TIMEOUT,
        selected_marker,
    );
    // The line must still end with the filled suggestion once Bash is done
    // redrawing, i.e. the cursor stays after the selected command.
    let selected_text = session.settle();
    assert!(
        selected_marker(&selected_text),
        "expected Down to select and fill the newest suggestion, got:\n{selected_text}"
    );

    session.clear();
    session.send(b"\r");
    session.wait_until(
        "Enter to accept the selected suggestion",
        DEFAULT_TIMEOUT,
        |text| text.contains("RRS_BASH_LOG"),
    );

    session.send(b"\x03");
}

#[test]
fn bash_honors_configured_suggestion_limit() {
    if !supports_writable_readline_line() {
        eprintln!("skipping Bash integration test: Bash 4+ is required");
        return;
    }
    let history = "git one\ngit two\ngit three\n";
    let config = "max_suggestions = 2\n";
    let mut session = start_bash(history, Some(config), "");

    session.send(b"git");
    session.wait_until(
        "the two newest suggestions after typing git",
        DEFAULT_TIMEOUT,
        |text| text.contains("git three") && text.contains("git two"),
    );
    let typed_text = session.settle();
    assert!(
        !typed_text.contains("git one"),
        "expected the configured limit to omit the oldest suggestion, got:\n{typed_text}"
    );

    session.send(b"\x03");
}

#[test]
fn bash_escape_hides_predictions_for_native_history() {
    if !supports_writable_readline_line() {
        eprintln!("skipping Bash integration test: Bash 4+ is required");
        return;
    }
    let history = "git status\necho RRS_BASH_OLDER\ngit log\n";
    let mut session = start_bash(history, None, "history -r ~/.bash_history\n");

    session.send(b"git");
    session.wait_for("git log", DEFAULT_TIMEOUT);
    session.settle();
    session.send_and_settle(b"\x1b");

    session.clear();
    for _ in 0..3 {
        session.send_and_settle(b"\x1b[A");
    }
    let history_text = session.output();
    assert!(
        history_text.contains("git log") && !history_text.contains("❯"),
        "expected Escape to hide predictions and Up to use native history, got:\n{history_text}"
    );

    session.send(b"\x03");
}

#[test]
fn bash_preserves_native_tab_completion() {
    if !supports_writable_readline_line() {
        eprintln!("skipping Bash integration test: Bash 4+ is required");
        return;
    }
    let mut session = start_bash("git status\n", None, "");

    session.send_and_settle(b"echo ~/rrsreadline_tab_");
    session.clear();
    session.send(b"\t");
    session.wait_until(
        "native Bash path completion after Tab",
        DEFAULT_TIMEOUT,
        |text| text.contains("target"),
    );

    session.send(b"\x03");
}

fn supports_writable_readline_line() -> bool {
    Command::new("bash")
        .args(["-c", "(( BASH_VERSINFO[0] >= 4 ))"])
        .status()
        .is_ok_and(|status| status.success())
}
