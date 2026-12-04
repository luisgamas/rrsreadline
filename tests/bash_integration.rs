//! End-to-end checks for the Bash/Readline adapter.
//!
//! Every session uses `PS1='$ '` and clears the screen after the setup, so
//! the rendered screen starts with the ready marker followed by the prompt.
//! Assertions use the `vt100` screen to check what the user actually sees.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use common::{DEFAULT_TIMEOUT, ShellOptions, ShellSession, shell_single_quote};
use std::process::Command;
use unicode_width::UnicodeWidthStr;

const BRANCH_HISTORY: &str = "echo RRS_BASH_STATUS\necho RRS_BASH_BRANCH\necho RRS_BASH_LOG\n";
const MARKER_HISTORY: &str = "echo RRS_OUTPUT_MARKER --one\necho RRS_OUTPUT_MARKER --two\n";

/// Starts Bash with `history` in `~/.bash_history` and runs `prelude`
/// followed by the rrsreadline integration.
fn start_bash(history: &str, config: Option<&str>, prelude: &str) -> ShellSession {
    let mut options = ShellOptions::bash()
        .history(".bash_history", history)
        .file("rrsreadline_tab_target", "");
    if let Some(config) = config {
        options = options.config(config);
    }
    start_with(options, prelude)
}

/// Starts `options` and runs `prelude` followed by the integration.
fn start_with(options: ShellOptions, prelude: &str) -> ShellSession {
    let mut session = options.spawn();
    let binary = env!("CARGO_BIN_EXE_rrsreadline");
    let setup = format!(
        "{prelude}PS1='$ '\neval \"$({} init bash)\"\nprintf '\\033[H\\033[2J'\n",
        shell_single_quote(binary)
    );
    session.run_setup(&setup, DEFAULT_TIMEOUT);
    session
}

/// Index of the row that shows `$ {line}` exactly.
fn prompt_row(rows: &[String], line: &str) -> Option<usize> {
    let prompt = format!("$ {line}").trim_end().to_owned();
    rows.iter().position(|row| *row == prompt)
}

/// Whether any row other than `except` contains `needle`.
fn shown_elsewhere(rows: &[String], needle: &str, except: Option<usize>) -> bool {
    rows.iter()
        .enumerate()
        .any(|(index, row)| Some(index) != except && row.contains(needle))
}

fn row_after(rows: &[String], index: usize) -> Option<&str> {
    rows.get(index + 1).map(String::as_str)
}

/// Waits until the list for `line` shows every entry of `expected`.
fn wait_for_list(session: &mut ShellSession, line: &str, expected: &[&str]) -> Vec<String> {
    let rows = session.wait_for_screen(
        &format!("the list for {line:?} with {expected:?}"),
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_row(rows, line).is_some_and(|prompt| {
                expected.iter().all(|entry| {
                    rows[prompt + 1..]
                        .iter()
                        .any(|row| row.trim_start_matches(['❯', '>', ' ']) == *entry)
                })
            })
        },
    );
    session.settle();
    rows
}

macro_rules! require_bash4 {
    () => {
        if !supports_writable_readline_line() {
            eprintln!("skipping Bash integration test: Bash 4.4+ is required");
            return;
        }
    };
}

#[test]
fn bash_can_render_navigate_and_preview_a_suggestion() {
    require_bash4!();
    let mut session = start_bash(BRANCH_HISTORY, None, "");

    session.send(b"echo");
    wait_for_list(
        &mut session,
        "echo",
        &[
            "echo RRS_BASH_LOG",
            "echo RRS_BASH_BRANCH",
            "echo RRS_BASH_STATUS",
        ],
    );

    session.send(b"\x1b[B");
    let rows = session.wait_for_screen(
        "Down to highlight and preview the newest suggestion",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_row(rows, "echo RRS_BASH_LOG")
                .is_some_and(|prompt| row_after(rows, prompt) == Some("❯ echo RRS_BASH_LOG"))
        },
    );
    session.settle();
    let prompt = prompt_row(&rows, "echo RRS_BASH_LOG").unwrap();
    assert_eq!(
        session.cursor(),
        (u16::try_from(prompt).unwrap(), 19),
        "the cursor must stay after the previewed command, screen:\n{}",
        session.screen_text()
    );

    session.send(b"\x03");
}

#[test]
fn bash_enter_accepts_the_highlighted_suggestion_and_hides_the_list() {
    require_bash4!();
    let mut session = start_bash(BRANCH_HISTORY, None, "");

    session.send(b"echo");
    wait_for_list(&mut session, "echo", &["echo RRS_BASH_LOG"]);
    session.send_and_settle(b"\x1b[B");
    session.send(b"\r");
    let rows = session.wait_for_screen(
        "Enter to accept the suggestion and hide the list",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_row(rows, "echo RRS_BASH_LOG").is_some_and(|prompt| {
                !shown_elsewhere(rows, "RRS_BASH", Some(prompt)) && !rows.iter().any(|r| r == "❯")
            })
        },
    );
    // The list must not come back for the accepted text and the command must
    // not have run.
    session.settle();
    let settled = session.screen();
    assert_eq!(rows, settled, "the screen changed after accepting");
    let prompt = prompt_row(&settled, "echo RRS_BASH_LOG").unwrap();
    assert_eq!(
        session.cursor(),
        (u16::try_from(prompt).unwrap(), 19),
        "the cursor must be at the end of the accepted line, screen:\n{}",
        session.screen_text()
    );

    // Editing the accepted line brings the list back for the new text.
    session.send(b"\x7f");
    wait_for_list(&mut session, "echo RRS_BASH_LO", &["echo RRS_BASH_LOG"]);

    session.send(b"\x03");
}

#[test]
fn bash_tab_accepts_the_highlighted_suggestion() {
    require_bash4!();
    let mut session = start_bash(BRANCH_HISTORY, None, "");

    session.send(b"echo");
    wait_for_list(&mut session, "echo", &["echo RRS_BASH_BRANCH"]);
    session.send_and_settle(b"\x1b[B");
    session.send_and_settle(b"\x1b[B");
    session.send(b"\t");
    session.wait_for_screen(
        "Tab to accept the highlighted suggestion and hide the list",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_row(rows, "echo RRS_BASH_BRANCH")
                .is_some_and(|prompt| !shown_elsewhere(rows, "RRS_BASH", Some(prompt)))
        },
    );
    session.settle();
    assert!(
        !shown_elsewhere(&session.screen(), "RRS_BASH_LOG", None),
        "the list came back after Tab, screen:\n{}",
        session.screen_text()
    );

    // Tab is native completion again once nothing is highlighted.
    session.send_and_settle(b"\x03");
    session.send_and_settle(b"echo ~/rrsreadline_tab_");
    session.clear();
    session.send(b"\t");
    session.wait_for("target", DEFAULT_TIMEOUT);

    session.send(b"\x03");
}

/// Types `echo RRS_OUTPUT_MARKER` and waits for its list.
fn type_marker_command(session: &mut ShellSession) {
    session.send(b"echo RRS_OUTPUT_MARKER");
    wait_for_list(
        session,
        "echo RRS_OUTPUT_MARKER",
        &[
            "echo RRS_OUTPUT_MARKER --two",
            "echo RRS_OUTPUT_MARKER --one",
        ],
    );
}

/// Checks that `command` ran with its output on the row right below the
/// prompt, followed by a new prompt, and no suggestion left anywhere.
fn assert_clean_execution(session: &mut ShellSession, command: &str, output: &str) {
    let description = format!("{command:?} to print {output:?} right below the prompt");
    session.wait_for_screen(&description, DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, command).is_some_and(|prompt| {
            row_after(rows, prompt) == Some(output) && row_after(rows, prompt + 1) == Some("$")
        })
    });
    session.settle();
    let rows = session.screen();
    let prompt = prompt_row(&rows, command).unwrap();
    assert_eq!(
        row_after(&rows, prompt),
        Some(output),
        "screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        row_after(&rows, prompt + 1),
        Some("$"),
        "screen:\n{}",
        rows.join("\n")
    );
    assert!(
        rows[prompt + 3..].iter().all(String::is_empty),
        "expected nothing below the new prompt, screen:\n{}",
        rows.join("\n")
    );
    for (index, row) in rows.iter().enumerate() {
        if index == prompt || index == prompt + 1 {
            continue;
        }
        assert!(
            !["--one", "--two", "❯"]
                .iter()
                .any(|text| row.contains(text)),
            "suggestion text left on row {index}, screen:\n{}",
            rows.join("\n")
        );
    }
}

#[test]
fn bash_clears_the_list_before_command_output() {
    require_bash4!();
    let mut session = start_bash(MARKER_HISTORY, None, "");

    type_marker_command(&mut session);
    session.send(b"\r");
    assert_clean_execution(&mut session, "echo RRS_OUTPUT_MARKER", "RRS_OUTPUT_MARKER");

    // The next prompt shows no list until something is typed.
    session.send(b"e");
    wait_for_list(&mut session, "e", &["echo RRS_OUTPUT_MARKER --two"]);

    session.send(b"\x03");
}

#[test]
fn bash_runs_an_accepted_suggestion_cleanly() {
    require_bash4!();
    let mut session = start_bash(MARKER_HISTORY, None, "");

    type_marker_command(&mut session);
    session.send_and_settle(b"\x1b[B");
    session.send(b"\r");
    session.wait_for_screen("Enter to accept --two", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_OUTPUT_MARKER --two")
            .is_some_and(|prompt| !shown_elsewhere(rows, "--one", Some(prompt)))
    });
    session.settle();
    session.send(b"\r");
    assert_clean_execution(
        &mut session,
        "echo RRS_OUTPUT_MARKER --two",
        "RRS_OUTPUT_MARKER --two",
    );

    session.send(b"\x03");
}

#[test]
fn bash_ctrl_c_and_empty_enter_leave_no_list() {
    require_bash4!();
    let mut session = start_bash(MARKER_HISTORY, None, "");

    type_marker_command(&mut session);
    session.send(b"\x03");
    let rows = session.wait_for_screen("Ctrl-C to clear the list", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "$ echo RRS_OUTPUT_MARKER^C")
            && rows.last().is_some_and(String::is_empty)
            && !rows
                .iter()
                .any(|row| row.contains("--one") || row.contains("--two"))
    });
    session.settle();
    let interrupted = rows
        .iter()
        .position(|row| row == "$ echo RRS_OUTPUT_MARKER^C")
        .unwrap();
    assert_eq!(row_after(&session.screen(), interrupted), Some("$"));

    session.send_and_settle(b"\r");
    let rows = session.screen();
    assert_eq!(
        row_after(&rows, interrupted + 1),
        Some("$"),
        "screen:\n{}",
        rows.join("\n")
    );
    assert!(
        !rows
            .iter()
            .any(|row| row.contains("--one") || row.contains("--two")),
        "expected no list after an empty Enter, screen:\n{}",
        rows.join("\n")
    );

    // Ctrl-G hides the list and keeps the line.
    type_marker_command(&mut session);
    session.send(b"\x07");
    session.wait_for_screen("Ctrl-G to hide the list", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_OUTPUT_MARKER").is_some()
            && !rows
                .iter()
                .any(|row| row.contains("--one") || row.contains("--two"))
    });

    session.send(b"\x03");
}

#[test]
fn bash_draws_the_list_when_the_prompt_is_at_the_bottom() {
    require_bash4!();
    let options = ShellOptions::bash()
        .history(".bash_history", BRANCH_HISTORY)
        .window_size(8, 80);
    let mut session = start_with(options, "");

    session.send(b"for i in 1 2 3 4 5 6 7 8 9 10; do echo row$i; done\r");
    session.wait_for_screen("output to fill the screen", DEFAULT_TIMEOUT, |rows| {
        rows.get(6).is_some_and(|row| row == "row10") && rows.get(7).is_some_and(|row| row == "$")
    });
    session.settle();

    session.send(b"echo");
    let rows = wait_for_list(
        &mut session,
        "echo",
        &[
            "echo RRS_BASH_LOG",
            "echo RRS_BASH_BRANCH",
            "echo RRS_BASH_STATUS",
        ],
    );
    let prompt = prompt_row(&rows, "echo").unwrap();
    assert_eq!(
        session.cursor(),
        (u16::try_from(prompt).unwrap(), 6),
        "the cursor must stay on the prompt, screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        rows[prompt - 1],
        "row10",
        "the prompt was corrupted:\n{}",
        rows.join("\n")
    );

    // Executing from the bottom still leaves the output right below.
    session.send(b" RRS_BOTTOM\r");
    session.wait_for_screen("output below the prompt", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_BOTTOM").is_some_and(|prompt| {
            row_after(rows, prompt) == Some("RRS_BOTTOM")
                && row_after(rows, prompt + 1) == Some("$")
        }) && !rows.iter().any(|row| row.contains("RRS_BASH"))
    });

    session.send(b"\x03");
}

#[test]
fn bash_truncates_long_suggestions_to_the_terminal_width() {
    require_bash4!();
    let long = format!("echo RRS_LONG {}", "x".repeat(100));
    let options = ShellOptions::bash()
        .history(".bash_history", format!("{long}\necho RRS_LONG short\n"))
        .window_size(12, 40);
    let mut session = start_with(options, "");

    session.send(b"echo RRS_LONG");
    let rows = wait_for_list(&mut session, "echo RRS_LONG", &["echo RRS_LONG short"]);
    let prompt = prompt_row(&rows, "echo RRS_LONG").unwrap();
    assert!(
        rows[prompt + 2].starts_with("  echo RRS_LONG xxx")
            && rows[prompt + 2].chars().count() < 40,
        "expected the long suggestion on one truncated row, screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        rows[prompt + 1],
        "  echo RRS_LONG short",
        "screen:\n{}",
        rows.join("\n")
    );

    session.send(b"\x03");
}

#[test]
fn bash_refreshes_the_list_after_non_ascii_input() {
    require_bash4!();
    let mut session = start_bash("echo nimbus\necho niño\n", None, "");

    session.send(b"echo ni");
    wait_for_list(&mut session, "echo ni", &["echo niño", "echo nimbus"]);

    session.send("ñ".as_bytes());
    let rows =
        session.wait_for_screen("the list for the non-ASCII text", DEFAULT_TIMEOUT, |rows| {
            prompt_row(rows, "echo niñ").is_some_and(|prompt| {
                row_after(rows, prompt) == Some("  echo niño")
                    && !shown_elsewhere(rows, "nimbus", None)
            })
        });
    session.settle();
    assert_eq!(rows, session.screen());

    session.send(b"\x03");
}

#[test]
fn bash_uses_an_ascii_marker_outside_utf8_locales() {
    require_bash4!();
    let options = ShellOptions::bash()
        .history(".bash_history", BRANCH_HISTORY)
        .env("LANG", "C");
    let mut session = start_with(options, "");

    session.send(b"echo");
    wait_for_list(&mut session, "echo", &["echo RRS_BASH_LOG"]);
    session.send(b"\x1b[B");
    session.wait_for_screen("an ASCII highlight marker", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "> echo RRS_BASH_LOG")
            && !rows.iter().any(|row| row.contains('❯'))
    });

    session.send(b"\x03");
}

#[test]
fn bash_reads_suggestions_from_histfile() {
    require_bash4!();
    let options = ShellOptions::bash()
        .history(".bash_history", "echo RRS_DEFAULT_HISTORY\n")
        .file("custom/history", "#1700000000\necho RRS_CUSTOM_HISTORY\n")
        .env_in_home("HISTFILE", "custom/history");
    let mut session = start_with(options, "");

    session.send(b"echo RRS_");
    wait_for_list(&mut session, "echo RRS_", &["echo RRS_CUSTOM_HISTORY"]);
    let rows = session.screen();
    assert!(
        !shown_elsewhere(&rows, "RRS_DEFAULT_HISTORY", None)
            && !shown_elsewhere(&rows, "#170", None),
        "expected only $HISTFILE entries, screen:\n{}",
        rows.join("\n")
    );

    session.send(b"\x03");
}

#[test]
fn bash_honors_configured_suggestion_limit() {
    require_bash4!();
    let history = "git one\ngit two\ngit three\n";
    let config = "max_suggestions = 2\n";
    let mut session = start_bash(history, Some(config), "");

    session.send(b"git");
    wait_for_list(&mut session, "git", &["git three", "git two"]);
    assert!(
        !shown_elsewhere(&session.screen(), "git one", None),
        "expected the configured limit to omit the oldest suggestion, screen:\n{}",
        session.screen_text()
    );

    session.send(b"\x03");
}

#[test]
fn bash_escape_hides_predictions_for_native_history() {
    require_bash4!();
    let history = "git status\necho RRS_BASH_OLDER\ngit log\n";
    let mut session = start_bash(history, None, "");
    // Native history holds exactly the history file.
    session.run_setup("history -c; history -r ~/.bash_history", DEFAULT_TIMEOUT);

    session.send(b"git");
    wait_for_list(&mut session, "git", &["git log"]);
    session.send_and_settle(b"\x1b");
    assert!(
        !shown_elsewhere(&session.screen(), "git log", None),
        "expected Escape to hide the list, screen:\n{}",
        session.screen_text()
    );

    session.clear();
    for _ in 0..3 {
        session.send_and_settle(b"\x1b[A");
    }
    let history_text = session.output();
    assert!(
        history_text.contains("git log") && !history_text.contains("❯"),
        "expected Escape to hide predictions and Up to use native history, got:\n{history_text}"
    );
    assert!(
        prompt_row(&session.screen(), "git status").is_some(),
        "expected three Up presses to reach the oldest entry, screen:\n{}",
        session.screen_text()
    );

    session.send(b"\x03");
}

#[test]
fn bash_up_without_suggestions_uses_native_history() {
    require_bash4!();
    let mut session = start_bash("echo RRS_FROM_FILE\n", None, "");

    // A command from this session is not in the history file yet; native
    // history still finds it.
    session.send(b"echo RRS_SESSION_ONLY\r");
    session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_SESSION_ONLY")
    });
    session.settle();
    session.send(b"\x1b[A");
    session.wait_for_screen("Up to recall the last command", DEFAULT_TIMEOUT, |rows| {
        rows.iter()
            .filter(|row| *row == "$ echo RRS_SESSION_ONLY")
            .count()
            == 2
    });

    session.send(b"\x03");
}

#[test]
fn bash_preserves_native_tab_completion() {
    require_bash4!();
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

#[test]
fn bash_keeps_existing_debug_trap_and_prompt_command() {
    require_bash4!();
    let prelude = "trap 'RRS_DEBUG_HITS=$((RRS_DEBUG_HITS + 1))' DEBUG\n\
                   PROMPT_COMMAND='printf \"RRS_PC_%s\\n\" \"$?\"'\n";
    let mut session = start_bash(BRANCH_HISTORY, None, prelude);

    session.send(b"false\r");
    session.wait_for_screen(
        "the user's PROMPT_COMMAND with $?",
        DEFAULT_TIMEOUT,
        |rows| rows.iter().any(|row| row == "RRS_PC_1"),
    );
    session.settle();

    // Evaluating the integration again must not chain it twice.
    let binary = shell_single_quote(env!("CARGO_BIN_EXE_rrsreadline"));
    session.run_setup(&format!("eval \"$({binary} init bash)\""), DEFAULT_TIMEOUT);
    session.send(
        b"trap -p DEBUG; echo \"RRS_HITS_$(( RRS_DEBUG_HITS > 0 ))\"; echo \"$PROMPT_COMMAND\"\r",
    );
    let rows = session.wait_for_screen("the user's DEBUG trap", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_HITS_1")
            && rows
                .iter()
                .any(|row| row.starts_with("__rrsreadline_prompt_reset"))
    });
    let text = rows.join("\n");
    assert!(
        text.contains("trap -- 'RRS_DEBUG_HITS=$((RRS_DEBUG_HITS + 1))' DEBUG"),
        "expected the user's DEBUG trap to be kept, screen:\n{text}"
    );
    assert!(
        text.contains("__rrsreadline_prompt_reset; printf \"RRS_PC_%s\\n\" \"$?\""),
        "expected PROMPT_COMMAND to be chained once, screen:\n{text}"
    );

    session.send(b"\x03");
}

#[test]
fn bash_chains_an_array_prompt_command() {
    require_bash4!();
    if !bash_at_least(5, 1) {
        eprintln!("skipping: PROMPT_COMMAND arrays need Bash 5.1+");
        return;
    }
    let prelude = "PROMPT_COMMAND=('printf \"RRS_PC_A_%s\\n\" \"$?\"' 'printf \"RRS_PC_B\\n\"')\n";
    let mut session = start_bash(BRANCH_HISTORY, None, prelude);

    session.send(b"false\r");
    session.wait_for_screen("both PROMPT_COMMAND entries", DEFAULT_TIMEOUT, |rows| {
        rows.windows(2)
            .any(|pair| pair[0] == "RRS_PC_A_1" && pair[1] == "RRS_PC_B")
    });

    session.send(b"\x03");
}

#[test]
fn bash_does_not_run_the_binary_for_every_pasted_character() {
    require_bash4!();
    let binary = env!("CARGO_BIN_EXE_rrsreadline");
    let counter = format!(
        "#!/bin/sh\necho call >> \"$HOME/rrs-calls\"\nexec {} \"$@\"\n",
        shell_single_quote(binary)
    );
    let options = ShellOptions::bash()
        .history(".bash_history", BRANCH_HISTORY)
        .file("rrs-counter", counter);
    let mut session = start_with(options, "chmod +x ~/rrs-counter\n");
    session.run_setup("_RRSREADLINE_BIN=~/rrs-counter", DEFAULT_TIMEOUT);

    // Bracketed paste is inserted by Readline without any lookup.
    session.send(b"\x1b[200~echo RRS_BASH\x1b[201~");
    session.wait_for_screen("the pasted text", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_BASH").is_some()
    });
    session.settle();
    assert_eq!(calls(&session), 0, "screen:\n{}", session.screen_text());

    // The next key shows the list for the whole line.
    session.send(b"_");
    wait_for_list(&mut session, "echo RRS_BASH_", &["echo RRS_BASH_LOG"]);
    assert_eq!(calls(&session), 1);

    // Keys that arrive together (typing ahead or a paste without bracketed
    // paste) are looked up once at the end.
    session.send_and_settle(b"\x03");
    let before = calls(&session);
    session.send(b"echo RRS_BASH_");
    wait_for_list(&mut session, "echo RRS_BASH_", &["echo RRS_BASH_LOG"]);
    let typed = calls(&session) - before;
    assert!(typed <= 2, "expected one lookup for the burst, got {typed}");

    session.send(b"\x03");
}

/// Rows that follow the prompt row, up to the first empty row.
fn list_after(rows: &[String], prompt: usize) -> Vec<&str> {
    rows[prompt + 1..]
        .iter()
        .map(String::as_str)
        .take_while(|row| !row.is_empty())
        .collect()
}

/// Asserts that the cursor is on `row`, `column`.
fn assert_cursor(session: &ShellSession, row: usize, column: u16) {
    assert_eq!(
        session.cursor(),
        (u16::try_from(row).unwrap(), column),
        "unexpected cursor position, screen:\n{}",
        session.screen_text()
    );
}

#[test]
fn bash_list_rows_follow_the_configuration_without_reinit() {
    require_bash4!();
    let history: String = (1..=12).map(|i| format!("git entry{i:02}\n")).collect();
    let options = ShellOptions::bash()
        .history(".bash_history", history)
        .config("max_suggestions = 2\n")
        .window_size(10, 80);
    let mut session = start_with(options, "");
    let config = session.home().join(".config/rrsreadline/config.toml");

    // Start at the bottom of the terminal.
    session.send(b"for i in $(seq 1 12); do echo row$i; done\r");
    session.wait_for_screen("output to fill the screen", DEFAULT_TIMEOUT, |rows| {
        rows.get(8).is_some_and(|row| row == "row12") && rows.get(9).is_some_and(|row| row == "$")
    });
    session.settle();

    session.send(b"git");
    let rows = wait_for_list(&mut session, "git", &["git entry12", "git entry11"]);
    let prompt = prompt_row(&rows, "git").unwrap();
    assert_eq!(
        list_after(&rows, prompt),
        ["  git entry12", "  git entry11"],
        "screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(rows[prompt - 1], "row12", "screen:\n{}", rows.join("\n"));
    assert_cursor(&session, prompt, 5);
    session.send_and_settle(b"\x03");

    // A larger limit applies from the next lookup, without evaluating the
    // integration again; the list is limited to the rows below the line.
    std::fs::write(&config, "max_suggestions = 50\n").unwrap();
    session.send(b"git");
    let rows = session.wait_for_screen("a list as tall as the screen", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "git").is_some_and(|prompt| {
            prompt == 0 && list_after(rows, prompt).len() == 9 && rows[9] == "  git entry04"
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    assert_eq!(rows[1], "  git entry12", "screen:\n{}", rows.join("\n"));
    assert_cursor(&session, 0, 5);
    session.send_and_settle(b"\x03");

    // A smaller one leaves no stale rows behind.
    std::fs::write(&config, "max_suggestions = 3\n").unwrap();
    session.send(b"git");
    let rows = session.wait_for_screen("a three-row list", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "git").is_some_and(|prompt| {
            list_after(rows, prompt) == ["  git entry12", "  git entry11", "  git entry10"]
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    let prompt = prompt_row(&rows, "git").unwrap();
    assert!(
        rows[prompt + 4..].iter().all(String::is_empty),
        "screen:\n{}",
        rows.join("\n")
    );
    assert_cursor(&session, prompt, 5);

    session.send(b"\x03");
}

#[test]
fn bash_scrolls_the_list_to_keep_the_highlight_visible() {
    require_bash4!();
    let history: String = (0..10)
        .map(|i| format!("echo RRS_SCROLL_{i:02}\n"))
        .collect();
    let options = ShellOptions::bash()
        .history(".bash_history", history)
        .window_size(6, 80);
    let mut session = start_with(options, "");
    let entries = |range: std::ops::RangeInclusive<usize>, selected: Option<usize>| {
        range
            .rev()
            .map(|i| {
                let marker = if Some(i) == selected { "❯ " } else { "  " };
                format!("{marker}echo RRS_SCROLL_{i:02}")
            })
            .collect::<Vec<_>>()
    };
    let expect = |session: &mut ShellSession, line: &str, rows: Vec<String>| {
        let screen = session.wait_for_screen(
            &format!("the list window {rows:?}"),
            DEFAULT_TIMEOUT,
            |screen| {
                prompt_row(screen, line).is_some_and(|prompt| list_after(screen, prompt) == rows)
            },
        );
        session.settle();
        assert_eq!(screen, session.screen());
    };

    // Ten suggestions, five rows below the line: the newest five are shown.
    session.send(b"echo RRS_SCROLL");
    expect(&mut session, "echo RRS_SCROLL", entries(5..=9, None));

    // Up wraps to the oldest entry and the window follows it.
    session.send(b"\x1b[A");
    expect(&mut session, "echo RRS_SCROLL_00", entries(0..=4, Some(0)));

    // Down wraps back to the newest one.
    session.send(b"\x1b[B");
    expect(&mut session, "echo RRS_SCROLL_09", entries(5..=9, Some(9)));

    // Moving past the last visible row scrolls by one.
    for _ in 0..4 {
        session.send_and_settle(b"\x1b[B");
    }
    expect(&mut session, "echo RRS_SCROLL_05", entries(5..=9, Some(5)));
    session.send(b"\x1b[B");
    expect(&mut session, "echo RRS_SCROLL_04", entries(4..=8, Some(4)));

    session.send(b"\x03");
}

#[test]
fn bash_fits_wide_characters_in_a_narrow_window() {
    require_bash4!();
    let long = format!("echo 漢字 {}", "東京都庁".repeat(6));
    let options = ShellOptions::bash()
        .history(".bash_history", format!("echo 漢字テスト\n{long}\n"))
        .window_size(12, 40);
    let mut session = start_with(options, "");

    // Every row of the list fits in 39 columns: the long entry is cut by
    // display width (2 columns per character), not by character count.
    let truncated = "echo 漢字 東京都庁東京都庁東京都庁東…";
    session.send("echo 漢".as_bytes());
    let rows = session.wait_for_screen("the list for wide characters", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo 漢").is_some_and(|prompt| {
            list_after(rows, prompt) == [format!("  {truncated}"), "  echo 漢字テスト".to_owned()]
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    let prompt = prompt_row(&rows, "echo 漢").unwrap();
    for row in &rows {
        assert!(row.width() < 40, "row too wide: {row:?}");
    }
    assert!(
        rows[prompt + 3..].iter().all(String::is_empty),
        "screen:\n{}",
        rows.join("\n")
    );
    assert_cursor(&session, prompt, 9);

    // Previewing the long entry wraps the line over two rows (Readline moves
    // the wide character that does not fit to the next row); the list
    // starts right below it.
    session.send(b"\x1b[B");
    let line = format!("$ {long}");
    let expected = [format!("❯ {truncated}"), "  echo 漢字テスト".to_owned()];
    let rows = session.wait_for_screen("the wrapped preview", DEFAULT_TIMEOUT, |rows| {
        rows.iter()
            .position(|row| row.starts_with("$ echo 漢字 東京"))
            .is_some_and(|first| {
                format!("{}{}", rows[first], rows[first + 1]) == line
                    && list_after(rows, first + 1) == expected
            })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    let first = rows.iter().position(|row| row.starts_with("$ ")).unwrap();
    assert!(
        rows[first].width() <= 40 && rows[first + 4..].iter().all(String::is_empty),
        "screen:\n{}",
        rows.join("\n")
    );
    assert_cursor(&session, first + 1, 20);

    session.send(b"\x03");
}

#[test]
fn bash_suggests_with_fuzzy_matching() {
    require_bash4!();
    let history = "git checkout main\necho RRS_UNRELATED\n";
    let mut session = start_bash(history, Some("matching = \"fuzzy\"\n"), "");

    session.send(b"gco");
    let rows = wait_for_list(&mut session, "gco", &["git checkout main"]);
    assert!(
        !shown_elsewhere(&rows, "RRS_UNRELATED", None),
        "screen:\n{}",
        rows.join("\n")
    );
    session.send_and_settle(b"\x1b[B");
    session.send(b"\r");
    session.wait_for_screen("the accepted fuzzy match", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "git checkout main")
            .is_some_and(|prompt| row_after(rows, prompt) == Some(""))
    });

    session.send(b"\x03");
}

#[test]
fn bash_redraws_the_list_for_the_new_width_after_a_resize() {
    require_bash4!();
    let long = format!("echo RRS_RESIZE {}", "x".repeat(100));
    let options = ShellOptions::bash()
        .history(".bash_history", format!("{long}\necho RRS_RESIZE short\n"))
        .window_size(12, 80);
    let mut session = start_with(options, "");
    // Narrow the terminal while the line is being edited. Without job
    // control the background `stty` may change the terminal size.
    session.run_setup(
        "set +m; (sleep 1; stty cols 40 </dev/tty) & true",
        DEFAULT_TIMEOUT,
    );

    session.send(b"echo RRS_RESIZE");
    wait_for_list(&mut session, "echo RRS_RESIZE", &["echo RRS_RESIZE short"]);
    std::thread::sleep(std::time::Duration::from_secs(3));
    session.settle();

    // Moving through the list renders the same suggestions for 40 columns.
    // (The emulator keeps 80 columns, so a wider row would be visible.)
    session.send(b"\x1b[B");
    let narrow = format!("  {}…", &long[..36]);
    let rows = session.wait_for_screen("the list for 40 columns", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_RESIZE short").is_some_and(|prompt| {
            list_after(rows, prompt) == ["❯ echo RRS_RESIZE short", narrow.as_str()]
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());

    session.send(b"\x03");
}

#[test]
fn bash_accepts_and_runs_a_multi_line_command() {
    require_bash4!();
    // Bash history files do not keep multi-line entries apart yet, so the
    // suggestions come from a Fish history through a wrapper that receives
    // the adapter's arguments: `suggest --shell bash --history-file FILE`
    // followed by the protocol options and the query.
    let binary = env!("CARGO_BIN_EXE_rrsreadline");
    let wrapper = format!(
        "#!/bin/sh\nshift 5\nexec {} suggest --shell fish --history-file \"$HOME/multi_history\" \"$@\"\n",
        shell_single_quote(binary)
    );
    let multi_history = "- cmd: for i in 1 2; do\\n  echo RRS_ML_$i\\ndone\n  when: 1700000000\n\
                         - cmd: echo RRS_ML_single\n  when: 1700000001\n";
    let options = ShellOptions::bash()
        .history(".bash_history", "")
        .file("multi_history", multi_history)
        .file("rrs-multi", wrapper);
    let mut session = start_with(options, "chmod +x ~/rrs-multi\n");
    session.run_setup("_RRSREADLINE_BIN=~/rrs-multi", DEFAULT_TIMEOUT);

    // The list shows the command on one row.
    let display = "for i in 1 2; do ↵   echo RRS_ML_$i ↵ done";
    session.send(b"for");
    let rows = session.wait_for_screen("the one-row multi-line entry", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "for")
            .is_some_and(|prompt| list_after(rows, prompt) == [format!("  {display}")])
    });
    session.settle();
    assert_eq!(rows, session.screen());

    // The preview holds the real command, one row per line.
    session.send(b"\x1b[B");
    let rows = session.wait_for_screen("the multi-line preview", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "for i in 1 2; do").is_some_and(|prompt| {
            list_after(rows, prompt)
                == ["  echo RRS_ML_$i", "done", format!("❯ {display}").as_str()]
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    let prompt = prompt_row(&rows, "for i in 1 2; do").unwrap();
    assert_cursor(&session, prompt + 2, 4);

    // Enter accepts it without running it.
    session.send(b"\r");
    let rows =
        session.wait_for_screen("the accepted multi-line command", DEFAULT_TIMEOUT, |rows| {
            prompt_row(rows, "for i in 1 2; do").is_some_and(|prompt| {
                list_after(rows, prompt) == ["  echo RRS_ML_$i", "done"]
                    && !rows.iter().any(|row| row.contains('↵'))
            })
        });
    session.settle();
    assert_eq!(rows, session.screen());
    assert_cursor(&session, prompt + 2, 4);

    // Enter again runs the loop; nothing of the list is left.
    session.send(b"\r");
    let rows = session.wait_for_screen("the loop output", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "for i in 1 2; do").is_some_and(|prompt| {
            list_after(rows, prompt) == ["  echo RRS_ML_$i", "done", "RRS_ML_1", "RRS_ML_2", "$"]
        })
    });
    session.settle();
    assert_eq!(rows, session.screen());
    assert!(
        !rows
            .iter()
            .any(|row| row.contains('↵') || row.contains('❯')),
        "screen:\n{}",
        rows.join("\n")
    );

    session.send(b"\x03");
}

const VI_HISTORY: &str = "echo RRS_VI_ONE\necho RRS_VI_TWO\necho RRS_VI_THREE\n";

/// Exercises the list in vi-insert mode and native history in vi-command
/// mode. Native history holds exactly [`VI_HISTORY`].
fn exercise_vi_mode(session: &mut ShellSession) {
    session.send(b"echo RRS_VI");
    wait_for_list(
        session,
        "echo RRS_VI",
        &["echo RRS_VI_THREE", "echo RRS_VI_TWO", "echo RRS_VI_ONE"],
    );

    // Down previews, Enter accepts without running.
    session.send_and_settle(b"\x1b[B");
    session.send(b"\r");
    session.wait_for_screen("Enter to accept in vi-insert", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_VI_THREE")
            .is_some_and(|prompt| !shown_elsewhere(rows, "RRS_VI", Some(prompt)))
    });
    session.settle();

    // Escape switches to vi-command mode: `x` deletes the character under
    // the cursor instead of being inserted.
    session.send_and_settle(b"\x1b");
    session.send(b"x");
    session.wait_for_screen("`x` in vi-command mode", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_VI_THRE")
            .is_some_and(|prompt| !shown_elsewhere(rows, "RRS_VI", Some(prompt)))
    });
    session.settle();

    // k, Up and j run native history in vi-command mode.
    for (keys, line) in [
        (&b"k"[..], "echo RRS_VI_THREE"),
        (b"k", "echo RRS_VI_TWO"),
        (b"\x1b[A", "echo RRS_VI_ONE"),
        (b"j", "echo RRS_VI_TWO"),
    ] {
        session.send(keys);
        session.wait_for_screen(
            &format!("native history to show {line:?}"),
            DEFAULT_TIMEOUT,
            |rows| {
                prompt_row(rows, line).is_some_and(|prompt| {
                    !shown_elsewhere(rows, "RRS_VI", Some(prompt))
                        && !rows.iter().any(|row| row.contains('❯'))
                })
            },
        );
        session.settle();
    }

    // Back in vi-insert mode, typing brings the list back.
    session.send(b"cc");
    session.wait_for_screen("an empty line", DEFAULT_TIMEOUT, |rows| {
        rows.last().is_some_and(String::is_empty) && prompt_row(rows, "").is_some()
    });
    session.settle();
    session.send(b"echo RRS_VI_O");
    wait_for_list(session, "echo RRS_VI_O", &["echo RRS_VI_ONE"]);

    // Escape hides the list; `A` appends and typing shows it again.
    session.send_and_settle(b"\x1b");
    assert!(
        !shown_elsewhere(&session.screen(), "RRS_VI_ONE", None),
        "expected Escape to hide the list, screen:\n{}",
        session.screen_text()
    );
    session.send(b"AN");
    wait_for_list(session, "echo RRS_VI_ON", &["echo RRS_VI_ONE"]);

    // Enter runs the line with no list left.
    session.send(b"\r");
    session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_VI_ON").is_some_and(|prompt| {
            list_after(rows, prompt) == ["RRS_VI_ON", "$"]
                && !rows.iter().any(|row| row.contains("RRS_VI_ONE"))
        })
    });
}

#[test]
fn bash_supports_vi_mode_enabled_before_the_integration() {
    require_bash4!();
    let mut session = start_bash(VI_HISTORY, None, "set -o vi\n");
    session.run_setup("history -c; history -r ~/.bash_history", DEFAULT_TIMEOUT);
    exercise_vi_mode(&mut session);
    session.send(b"\x03");
}

#[test]
fn bash_supports_vi_mode_enabled_after_the_integration() {
    require_bash4!();
    let mut session = start_bash(VI_HISTORY, None, "");
    session.run_setup(
        "set -o vi; history -c; history -r ~/.bash_history",
        DEFAULT_TIMEOUT,
    );
    exercise_vi_mode(&mut session);

    // Back to emacs mode, everything still works.
    session.run_setup("set -o emacs", DEFAULT_TIMEOUT);
    session.send(b"echo RRS_VI");
    wait_for_list(&mut session, "echo RRS_VI", &["echo RRS_VI_THREE"]);
    session.send_and_settle(b"\x1b");
    assert!(
        prompt_row(&session.screen(), "echo RRS_VI").is_some()
            && !shown_elsewhere(&session.screen(), "RRS_VI_THREE", None),
        "screen:\n{}",
        session.screen_text()
    );

    session.send(b"\x03");
}

fn calls(session: &ShellSession) -> usize {
    std::fs::read_to_string(session.home().join("rrs-calls"))
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

/// The adapter requires Bash 4.4+, matching the guard in the generated script.
fn supports_writable_readline_line() -> bool {
    bash_at_least(4, 4)
}

fn bash_at_least(major: u32, minor: u32) -> bool {
    Command::new("bash")
        .args([
            "-c",
            &format!(
                "(( BASH_VERSINFO[0] > {major} || (BASH_VERSINFO[0] == {major} && BASH_VERSINFO[1] >= {minor}) ))"
            ),
        ])
        .status()
        .is_ok_and(|status| status.success())
}
