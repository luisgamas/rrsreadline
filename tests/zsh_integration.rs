//! End-to-end checks for the Zsh/ZLE adapter.
//!
//! These tests intentionally use a real pseudo-terminal. ZLE only processes
//! key events and redraws its line editor while it owns a terminal, so a
//! normal child process or generated-script assertion cannot verify this
//! integration.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use common::{DEFAULT_TIMEOUT, ShellOptions, ShellSession, shell_single_quote};
use std::time::Duration;

/// `compinit` can be slow on a clean CI runner.
const COMPINIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Starts Zsh with `history` in `~/.zsh_history` and runs `prelude`, the
/// rrsreadline integration and then `epilogue`.
fn start_zsh(history: &str, prelude: &str, epilogue: &str, timeout: Duration) -> ShellSession {
    let mut session = ShellOptions::zsh()
        .history(".zsh_history", history)
        .file("rrsreadline_tab_target", "")
        .dir("Documents")
        .spawn();
    let binary = env!("CARGO_BIN_EXE_rrsreadline");
    let setup = format!(
        "{prelude}eval \"$({} init zsh)\"\n{epilogue}",
        shell_single_quote(binary)
    );
    session.run_setup(&setup, timeout);
    session
}

#[test]
fn zsh_can_render_navigate_and_accept_a_suggestion() {
    let history = "git status\ngit branch\ngit log\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_until("suggestions after typing git", DEFAULT_TIMEOUT, |text| {
        text.contains("git log") && text.contains("git branch") && text.contains("git status")
    });
    session.settle();

    session.clear();
    session.send(b"\x1b[B");
    session.wait_until(
        "Down to select the newest suggestion",
        DEFAULT_TIMEOUT,
        |text| text.contains("❯ git log"),
    );
    session.settle();

    session.clear();
    session.send(b"\t");
    session.wait_until(
        "Tab to accept the selected suggestion",
        DEFAULT_TIMEOUT,
        |text| text.contains("git log"),
    );

    session.send(b"\x03");
}

#[test]
fn zsh_escape_hides_predictions_for_native_history() {
    let history = "git status\necho RRS_ZSH_OLDER\ngit log\n";
    let mut session = start_zsh(history, "fc -R ~/.zsh_history\n", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for("git log", DEFAULT_TIMEOUT);
    session.settle();
    // A lone Escape is only dispatched after KEYTIMEOUT, so wait for the
    // redraw it causes before sending the next escape sequence.
    session.send_and_settle(b"\x1b");

    session.clear();
    session.send(b"\x1b[12~");
    session.wait_until("F2 to show predictions again", DEFAULT_TIMEOUT, |text| {
        text.contains("git log")
    });
    session.settle();

    session.clear();
    let hidden_text = session.send_and_settle(b"\x1b[12~");
    assert!(
        !hidden_text.contains("git log"),
        "expected F2 to hide predictions, got:\n{hidden_text}"
    );

    session.clear();
    for _ in 0..4 {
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
fn zsh_preserves_native_tab_completion() {
    let mut session = start_zsh("git status\n", "", "", DEFAULT_TIMEOUT);

    session.send_and_settle(b"echo ~/rrsreadline_tab_");
    session.clear();
    session.send(b"\t");
    session.wait_until(
        "native Zsh path completion after Tab",
        DEFAULT_TIMEOUT,
        |text| text.contains("target"),
    );

    session.send(b"\x03");
}

#[test]
fn zsh_preserves_completion_matcher_styles() {
    let mut session = start_zsh(
        "git status\n",
        "autoload -Uz compinit\ncompinit -i\nzstyle ':completion:*' matcher-list 'm:{a-zA-Z}={A-Za-z}'\n",
        "_rrsreadline_test_dump_buffer() { print -r -- \"\\nRRS_BUFFER=<$BUFFER>\\n\"; }\nzle -N _rrsreadline_test_dump_buffer\nbindkey '^X^V' _rrsreadline_test_dump_buffer\n",
        COMPINIT_TIMEOUT,
    );

    session.send_and_settle(b"cd doc");
    session.send_and_settle(b"\t");

    session.clear();
    session.send(b"\x18\x16");
    session.wait_for("RRS_BUFFER=<", DEFAULT_TIMEOUT);
    let buffer_dump_text = session.settle();
    assert!(
        buffer_dump_text.contains("Documents"),
        "expected the configured case-insensitive matcher to complete Documents, got:\n{buffer_dump_text}"
    );

    session.send(b"\x03");
}

#[test]
fn zsh_suggestions_are_rendered_below_the_prompt_on_screen() {
    let history = "git status\ngit log\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    let rows = session.wait_for_screen(
        "the suggestion list on the rendered screen",
        DEFAULT_TIMEOUT,
        |rows| {
            rows.iter().any(|row| row.ends_with("% git"))
                && rows.iter().any(|row| row.trim() == "git log")
                && rows.iter().any(|row| row.trim() == "git status")
        },
    );
    let prompt_row = rows
        .iter()
        .position(|row| row.ends_with("% git"))
        .unwrap_or_else(|| {
            panic!(
                "prompt row with the typed buffer, screen:\n{}",
                rows.join("\n")
            )
        });
    assert_eq!(
        rows[prompt_row + 1].trim(),
        "git log",
        "expected the newest suggestion right below the prompt, screen:\n{}",
        session.screen_text()
    );
}
