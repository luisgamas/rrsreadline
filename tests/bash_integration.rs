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
