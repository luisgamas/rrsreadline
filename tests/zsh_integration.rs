//! End-to-end checks for the Zsh/ZLE adapter.
//!
//! These tests intentionally use a real pseudo-terminal. ZLE only processes
//! key events and redraws its line editor while it owns a terminal, so a
//! normal child process or generated-script assertion cannot verify this
//! integration. Visual expectations are asserted on the rendered screen
//! (`vt100`), which is what the user actually sees.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use common::{DEFAULT_TIMEOUT, ShellOptions, ShellSession, shell_single_quote};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

/// `compinit` can be slow on a clean CI runner.
const COMPINIT_TIMEOUT: Duration = Duration::from_secs(30);

const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const LEFT: &[u8] = b"\x1b[D";
const RIGHT: &[u8] = b"\x1b[C";
const F2: &[u8] = b"\x1b[12~";
const BACKSPACE: &[u8] = b"\x7f";

/// Starts Zsh with `history` in `~/.zsh_history` and runs `prelude`, the
/// rrsreadline integration and then `epilogue`.
fn start_zsh(history: &str, prelude: &str, epilogue: &str, timeout: Duration) -> ShellSession {
    start_zsh_with(
        ShellOptions::zsh().history(".zsh_history", history),
        prelude,
        epilogue,
        timeout,
    )
}

fn start_zsh_with(
    options: ShellOptions,
    prelude: &str,
    epilogue: &str,
    timeout: Duration,
) -> ShellSession {
    let mut session = options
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

/// Index of the last row showing the prompt (`%` from `zsh -f`) followed by
/// exactly `buffer`.
fn prompt_row(rows: &[String], buffer: &str) -> Option<usize> {
    let suffix = format!("% {buffer}");
    rows.iter()
        .rposition(|row| row.ends_with(&suffix) || (buffer.is_empty() && row.ends_with('%')))
}

/// The rows right below `prompt`, trimmed, up to the first blank row.
fn rows_below(rows: &[String], prompt: usize) -> Vec<String> {
    rows.iter()
        .skip(prompt + 1)
        .map(|row| row.trim().to_owned())
        .take_while(|row| !row.is_empty())
        .collect()
}

/// Whether the prompt with `buffer` is the last non-blank row of the screen,
/// i.e. no suggestion list is drawn below it.
fn prompt_without_list(rows: &[String], buffer: &str) -> bool {
    prompt_row(rows, buffer).is_some_and(|prompt| {
        rows.iter().skip(prompt + 1).all(|row| row.is_empty())
            && rows.iter().rposition(|row| !row.is_empty()) == Some(prompt)
    })
}

/// Whether `list` is drawn right below the prompt with `buffer`.
fn prompt_with_list(rows: &[String], buffer: &str, list: &[&str]) -> bool {
    prompt_row(rows, buffer).is_some_and(|prompt| rows_below(rows, prompt) == list)
}

fn assert_no_row_contains(session: &ShellSession, needle: &str) {
    let screen = session.screen_text();
    assert!(
        !screen.contains(needle),
        "expected no {needle:?} on screen, screen:\n{screen}"
    );
}

#[test]
fn zsh_can_render_navigate_and_accept_a_suggestion() {
    let history = "git status\ngit branch\ngit log\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("suggestions after typing git", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git branch", "git status"])
    });

    session.send(DOWN);
    session.wait_for_screen(
        "Down to highlight the newest item",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "git", &["❯ git log", "git branch", "git status"]),
    );
    session.send(DOWN);
    session.wait_for_screen("Down to move the highlight", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "❯ git branch", "git status"])
    });
    session.send(UP);
    session.send(UP);
    session.wait_for_screen("Up to wrap to the oldest item", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git branch", "❯ git status"])
    });

    session.send(b"\t");
    session.wait_for_screen(
        "Tab to accept the highlighted item and hide the list",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "git status"),
    );
    session.settle();
    assert!(
        prompt_without_list(&session.screen(), "git status"),
        "expected the list to stay hidden after accepting, screen:\n{}",
        session.screen_text()
    );
    assert_eq!(
        session.cursor().1 as usize,
        session.screen()[prompt_row(&session.screen(), "git status").unwrap()].len(),
        "expected the cursor at the end of the accepted buffer"
    );
}

#[test]
fn zsh_accepted_suggestion_hides_the_list_until_the_buffer_changes() {
    let history = "git status\ngit log --oneline\ngit log\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git log --oneline", "git status"])
    });
    session.send(DOWN);
    session.wait_for_screen("the newest item highlighted", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(
            rows,
            "git",
            &["❯ git log", "git log --oneline", "git status"],
        )
    });

    // (a) Enter on a highlighted item accepts it and removes the list.
    session.send(b"\r");
    session.wait_for_screen(
        "Enter to accept the item without a list",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "git log"),
    );
    session.settle();
    assert!(
        prompt_without_list(&session.screen(), "git log"),
        "expected the list to stay hidden while the buffer is unchanged, screen:\n{}",
        session.screen_text()
    );

    // Moving the cursor does not change the buffer.
    session.send_and_settle(LEFT);
    session.send_and_settle(RIGHT);
    assert!(
        prompt_without_list(&session.screen(), "git log"),
        "expected cursor movement to keep the list hidden, screen:\n{}",
        session.screen_text()
    );

    // (b) Editing the buffer brings the list back for the new text.
    session.send(BACKSPACE);
    session.wait_for_screen(
        "Backspace to show suggestions for the edited text",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "git lo", &["git log", "git log --oneline"]),
    );

    session.send(b"x");
    session.wait_for_screen("typing to keep the list updated", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git lox")
    });
    session.send(BACKSPACE);
    session.send(b"g");
    session.wait_for_screen("typing to keep the list updated", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git log", &["git log --oneline"])
    });
}

#[test]
fn zsh_executing_a_command_removes_the_list_before_its_output() {
    let history = "echo RRS_OUTPUT_MARKER --first-suggestion\n\
                   echo RRS_OUTPUT_MARKER --second-suggestion\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"echo RRS_OUTPUT_MARKER");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(
            rows,
            "echo RRS_OUTPUT_MARKER",
            &[
                "echo RRS_OUTPUT_MARKER --second-suggestion",
                "echo RRS_OUTPUT_MARKER --first-suggestion",
            ],
        )
    });

    // (c) Enter with nothing highlighted executes the typed line.
    session.send(b"\r");
    let rows = session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_OUTPUT_MARKER") && prompt_without_list(rows, "")
    });
    session.settle();
    let rows_after = session.screen();
    assert_eq!(
        rows, rows_after,
        "expected the next prompt to stay without a list"
    );

    let prompt = prompt_row(&rows, "echo RRS_OUTPUT_MARKER")
        .unwrap_or_else(|| panic!("prompt row with the command, screen:\n{}", rows.join("\n")));
    assert_eq!(
        rows[prompt + 1],
        "RRS_OUTPUT_MARKER",
        "expected the output right after the prompt row, screen:\n{}",
        rows.join("\n")
    );
    assert!(
        rows[prompt + 2].ends_with('%'),
        "expected the next prompt right after the output, screen:\n{}",
        rows.join("\n")
    );
    assert_no_row_contains(&session, "-suggestion");
}

#[test]
fn zsh_command_executed_after_accepting_a_suggestion_leaves_no_list() {
    let history = "echo RRS_ACCEPTED_MARKER\necho RRS_OTHER_ENTRY\n";
    let mut session = start_zsh(history, "", "", DEFAULT_TIMEOUT);

    session.send(b"echo RRS_");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(
            rows,
            "echo RRS_",
            &["echo RRS_OTHER_ENTRY", "echo RRS_ACCEPTED_MARKER"],
        )
    });
    session.send(UP);
    session.wait_for_screen("the oldest item highlighted", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(
            rows,
            "echo RRS_",
            &["echo RRS_OTHER_ENTRY", "❯ echo RRS_ACCEPTED_MARKER"],
        )
    });
    session.send(b"\r");
    session.wait_for_screen("the accepted item", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "echo RRS_ACCEPTED_MARKER")
    });

    // (d) A second Enter executes the accepted command.
    session.send(b"\r");
    let rows = session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_ACCEPTED_MARKER") && prompt_without_list(rows, "")
    });
    let prompt = prompt_row(&rows, "echo RRS_ACCEPTED_MARKER").unwrap();
    assert_eq!(rows[prompt + 1], "RRS_ACCEPTED_MARKER");
    assert!(rows[prompt + 2].ends_with('%'));
    session.settle();
    assert_no_row_contains(&session, "RRS_OTHER_ENTRY");
}

#[test]
fn zsh_ctrl_c_ctrl_g_and_empty_enter_leave_no_list() {
    // The integration chains an existing TRAPINT to erase the list.
    let prelude = "TRAPINT() { print -n x >> ~/user-trapint.log; return $(( 128 + $1 )); }\n";
    let mut session = start_zsh("git status\ngit log\n", prelude, "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });

    session.send(b"\x03");
    session.wait_for_screen(
        "Ctrl-C to abort the line and show a new prompt",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "") && prompt_row(rows, "git").is_some(),
    );
    session.settle();
    let rows = session.screen();
    let aborted = prompt_row(&rows, "git").unwrap();
    assert!(
        rows[aborted + 1].ends_with('%') && prompt_without_list(&rows, ""),
        "expected only a new prompt after Ctrl-C, screen:\n{}",
        rows.join("\n")
    );
    assert!(!rows.iter().any(|row| row.trim() == "git log"));
    assert!(
        session.home().join("user-trapint.log").exists(),
        "expected the user's TRAPINT to keep running"
    );

    session.send(b"\r");
    session.wait_for_screen(
        "empty Enter to show a new prompt",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_without_list(rows, "")
                && prompt_row(rows, "git").is_some_and(|row| rows[row + 2].ends_with('%'))
        },
    );
    session.settle();
    assert!(prompt_without_list(&session.screen(), ""));
    assert!(!session.screen().iter().any(|row| row.trim() == "git log"));

    session.send(b"git st");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git st", &["git status"])
    });
    session.send(b"\x07");
    session.wait_for_screen(
        "Ctrl-G to abort the line and show a new prompt",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_without_list(rows, "")
                && prompt_row(rows, "git st").is_some_and(|row| rows[row + 1].ends_with('%'))
        },
    );
    session.settle();
    assert!(
        !session
            .screen()
            .iter()
            .any(|row| row.trim() == "git status")
    );
}

#[test]
fn zsh_does_not_rerun_the_binary_while_the_query_is_unchanged() {
    let mut session = start_zsh(
        "git status\ngit log\n",
        "",
        "_RRSREADLINE_BIN=~/rrs-wrapper\n",
        DEFAULT_TIMEOUT,
    );
    let log = session.home().join("rrs-suggest-calls.log");
    let wrapper = session.home().join("rrs-wrapper");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\nexec {} \"$@\"\n",
            shell_single_quote(log.to_str().unwrap()),
            shell_single_quote(env!("CARGO_BIN_EXE_rrsreadline")),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let calls = |log: &Path| -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    };

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.settle();
    let typed = calls(&log);
    assert_eq!(
        typed.last().map(String::as_str),
        Some("suggest --shell zsh --history-file  --null --display-width 117 -- git"),
        "expected HISTFILE, protocol v2 options and `--` to be passed, calls: {typed:?}"
    );

    for keys in [DOWN, DOWN, UP, F2, F2, DOWN] {
        session.send_and_settle(keys);
    }
    assert!(
        prompt_with_list(&session.screen(), "git", &["❯ git log", "git status"]),
        "screen:\n{}",
        session.screen_text()
    );
    assert_eq!(
        calls(&log),
        typed,
        "navigation must reuse the cached suggestions"
    );

    session.send_and_settle(b" ");
    session.send_and_settle(BACKSPACE);
    assert_eq!(
        calls(&log).len(),
        typed.len() + 2,
        "calls: {:?}",
        calls(&log)
    );
}

#[test]
fn zsh_application_cursor_mode_arrows_navigate() {
    let mut session = start_zsh(
        "git status\ngit log\n",
        "",
        "echoti smkx\n",
        DEFAULT_TIMEOUT,
    );

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.send(b"\x1bOB");
    session.wait_for_screen("application-mode Down", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["❯ git log", "git status"])
    });
    session.send(b"\x1bOA");
    session.wait_for_screen("application-mode Up", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "❯ git status"])
    });
}

#[test]
fn zsh_vi_insert_mode_navigates_and_accepts() {
    let mut session = start_zsh("git status\ngit log\n", "bindkey -v\n", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.send(DOWN);
    session.wait_for_screen("Down in viins", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["❯ git log", "git status"])
    });
    session.send(b"\r");
    session.wait_for_screen("Enter to accept in viins", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git log")
    });
}

#[test]
fn zsh_keeps_existing_zle_hooks_running() {
    let prelude = "_rrs_user_redraw() { print -n x >> ~/user-redraw.log; }\n\
                   zle -N zle-line-pre-redraw _rrs_user_redraw\n\
                   autoload -Uz add-zle-hook-widget\n\
                   _rrs_user_finish() { print -n x >> ~/user-finish.log; }\n\
                   add-zle-hook-widget line-finish _rrs_user_finish\n";
    let mut session = start_zsh("echo RRS_HOOK_SUGGESTION\n", prelude, "", DEFAULT_TIMEOUT);
    let redraw_log = session.home().join("user-redraw.log");
    let finish_log = session.home().join("user-finish.log");
    let _ = std::fs::remove_file(&redraw_log);
    let _ = std::fs::remove_file(&finish_log);

    session.send(b"echo RRS_HOOK");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo RRS_HOOK", &["echo RRS_HOOK_SUGGESTION"])
    });
    assert!(
        redraw_log.exists(),
        "expected the user's zle-line-pre-redraw widget to keep running"
    );

    session.send(b"\r");
    session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_HOOK") && prompt_without_list(rows, "")
    });
    assert!(
        finish_log.exists(),
        "expected the user's add-zle-hook-widget line-finish hook to keep running"
    );
}

#[test]
fn zsh_uses_an_ascii_marker_outside_utf8_locales() {
    let mut session = start_zsh_with(
        ShellOptions::zsh()
            .history(".zsh_history", "git status\ngit log\n")
            .env("LANG", "C"),
        "",
        "",
        DEFAULT_TIMEOUT,
    );

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.clear();
    session.send(DOWN);
    session.wait_for_screen("an ASCII highlight marker", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["> git log", "git status"])
    });
    assert!(!session.output().contains('❯'));
}

#[test]
fn zsh_reads_the_history_file_from_histfile() {
    let mut session = start_zsh_with(
        ShellOptions::zsh()
            .history("custom/zsh-history", "echo RRS_CUSTOM_HISTFILE\n")
            .env_in_home("HISTFILE", "custom/zsh-history"),
        "",
        "",
        DEFAULT_TIMEOUT,
    );

    session.send(b"echo RRS_C");
    session.wait_for_screen("suggestions from $HISTFILE", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo RRS_C", &["echo RRS_CUSTOM_HISTFILE"])
    });
}

#[test]
fn zsh_hidden_list_falls_back_to_the_previously_bound_widget() {
    let history = "git status\necho RRS_NOT_A_PREFIX_MATCH\ngit log\ngit diff\n";
    let prelude = "fc -R ~/.zsh_history\n\
                   autoload -Uz up-line-or-beginning-search\n\
                   zle -N up-line-or-beginning-search\n\
                   bindkey '^[[A' up-line-or-beginning-search\n";
    let mut session = start_zsh(history, prelude, "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git diff", "git log", "git status"])
    });
    session.send(b"\x1b");
    session.wait_for_screen("Escape to hide predictions", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git")
    });
    session.settle();

    // up-line-or-beginning-search only visits entries starting with `git`,
    // and repeated presses keep searching with the original prefix.
    for expected in ["git diff", "git log", "git status"] {
        session.send(UP);
        session.wait_for_screen(
            &format!("Up to recall {expected:?} by prefix"),
            DEFAULT_TIMEOUT,
            |rows| prompt_without_list(rows, expected),
        );
        session.settle();
    }
}

#[test]
fn zsh_escape_binding_can_be_disabled() {
    let mut session = start_zsh("", "RRSREADLINE_BIND_ESCAPE=0\n", "", DEFAULT_TIMEOUT);

    session.send(b"bindkey -M emacs '^['; bindkey -M emacs '^[[A'\r");
    let text = session.wait_for("_rrsreadline_up", DEFAULT_TIMEOUT);
    assert!(
        text.contains("\"^[\" undefined-key"),
        "expected Escape to stay unbound, got:\n{text}"
    );
}

#[test]
fn zsh_escape_hides_predictions_for_native_history() {
    let history = "git status\necho RRS_ZSH_OLDER\ngit log\n";
    let mut session = start_zsh(history, "fc -R ~/.zsh_history\n", "", DEFAULT_TIMEOUT);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    // A lone Escape is only dispatched after KEYTIMEOUT, so wait for the
    // redraw it causes before sending the next escape sequence.
    session.send(b"\x1b");
    session.wait_for_screen("Escape to hide predictions", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git")
    });
    session.settle();

    session.send(F2);
    session.wait_for_screen("F2 to show predictions again", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.send(F2);
    session.wait_for_screen("F2 to hide predictions", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git")
    });

    for _ in 0..4 {
        session.send_and_settle(UP);
    }
    let rows = session.screen();
    assert!(
        rows.iter()
            .any(|row| row.contains("% git") || row.contains("% echo"))
            && !rows.iter().any(|row| row.contains('❯')),
        "expected Up to use native history without a list, screen:\n{}",
        rows.join("\n")
    );
    assert!(
        prompt_without_list(&rows, "git status"),
        "expected native history to reach the oldest entry, screen:\n{}",
        rows.join("\n")
    );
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
        |rows| prompt_with_list(rows, "git", &["git log", "git status"]),
    );
    let prompt_row = prompt_row(&rows, "git").unwrap();
    assert_eq!(
        rows[prompt_row + 1].trim(),
        "git log",
        "expected the newest suggestion right below the prompt, screen:\n{}",
        session.screen_text()
    );
}
