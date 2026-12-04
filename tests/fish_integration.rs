//! End-to-end checks for the Fish adapter.
//!
//! Fish only runs its key bindings and repaints its command line while it
//! owns a terminal, so these tests drive a real `fish` in a pseudo-terminal
//! and assert on the rendered screen (`vt100`), which is what the user sees.
//!
//! Fish runs with `XDG_CONFIG_HOME` and `XDG_DATA_HOME` inside the fake
//! `HOME`, a minimal `config.fish` (no greeting, a `$ ` prompt) that loads
//! the integration, and a history file in Fish's own format. The tests are
//! skipped when `fish` 4.0 or newer is not on `PATH` (or in
//! `$RRSREADLINE_TEST_FISH`), unless `RRSREADLINE_REQUIRE_FISH=1`, which CI
//! sets so that a missing Fish fails instead.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use common::{DEFAULT_TIMEOUT, ShellOptions, ShellSession, shell_single_quote};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const LEFT: &[u8] = b"\x1b[D";
const RIGHT: &[u8] = b"\x1b[C";
const BACKSPACE: &[u8] = b"\x7f";

/// The Fish binary under test.
fn fish() -> String {
    std::env::var("RRSREADLINE_TEST_FISH").unwrap_or_else(|_| "fish".to_owned())
}

/// Whether Fish 4.0 or newer is available, which the integration requires.
fn fish_available() -> bool {
    let Ok(output) = Command::new(fish()).arg("--version").output() else {
        return false;
    };
    // `fish, version 4.9.3`
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.rsplit(' ').next().unwrap_or_default().trim();
    version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 4)
}

macro_rules! require_fish {
    () => {
        if !fish_available() {
            assert!(
                std::env::var("RRSREADLINE_REQUIRE_FISH").as_deref() != Ok("1"),
                "fish 4.0 or newer is required (RRSREADLINE_REQUIRE_FISH=1)"
            );
            eprintln!("skipping Fish integration test: fish 4.0 or newer is required");
            return;
        }
    };
}

/// Formats commands as a Fish history file, oldest first. `\n` inside a
/// command must already be escaped as Fish does (`\\n`).
fn fish_history(commands: &[&str]) -> String {
    commands
        .iter()
        .enumerate()
        .map(|(index, command)| format!("- cmd: {command}\n  when: {}\n", 1_700_000_000 + index))
        .collect()
}

/// Options for a Fish session with `history` in the default history file.
fn fish_options(history: &[&str]) -> ShellOptions {
    ShellOptions::new([fish(), "-i".to_owned()])
        .env_in_home("XDG_CONFIG_HOME", ".config")
        .env_in_home("XDG_DATA_HOME", ".local/share")
        .history(".local/share/fish/fish_history", fish_history(history))
}

/// Starts Fish with a `config.fish` that runs `prelude`, loads the
/// integration and then runs `epilogue`, and waits for the first prompt.
fn start_fish_with(options: ShellOptions, prelude: &str, epilogue: &str) -> ShellSession {
    let config = format!(
        "set -g fish_greeting\n\
         function fish_prompt; printf '$ '; end\n\
         {prelude}\n\
         {} init fish | source\n\
         {epilogue}\n",
        shell_single_quote(env!("CARGO_BIN_EXE_rrsreadline"))
    );
    let mut session = options
        .file(".config/fish/config.fish", config)
        .file("rrsreadline_tab_target", "")
        .spawn();
    session.wait_for_screen("the first prompt", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "").is_some()
    });
    session.settle();
    session
}

fn start_fish(history: &[&str]) -> ShellSession {
    start_fish_with(fish_options(history), "", "")
}

/// Index of the last row showing the prompt (`$ `) followed by exactly
/// `buffer`.
fn prompt_row(rows: &[String], buffer: &str) -> Option<usize> {
    let suffix = format!("$ {buffer}");
    rows.iter()
        .rposition(|row| row.ends_with(&suffix) || (buffer.is_empty() && row.ends_with('$')))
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
    prompt_row(rows, buffer)
        .is_some_and(|prompt| rows.iter().rposition(|row| !row.is_empty()) == Some(prompt))
}

/// Whether `list` is drawn right below the prompt with `buffer`.
fn prompt_with_list(rows: &[String], buffer: &str, list: &[&str]) -> bool {
    prompt_row(rows, buffer).is_some_and(|prompt| rows_below(rows, prompt) == list)
}

/// Whether the prompt with `buffer` is followed by exactly `list` and then
/// by the bottom of the screen.
fn list_fills_the_screen(rows: &[String], buffer: &str, list: &[String]) -> bool {
    prompt_row(rows, buffer).is_some_and(|prompt| {
        prompt + 1 + list.len() == rows.len() && rows_below(rows, prompt) == list
    })
}

fn assert_no_row_contains(session: &ShellSession, needle: &str) {
    let screen = session.screen_text();
    assert!(
        !screen.contains(needle),
        "expected no {needle:?} on screen, screen:\n{screen}"
    );
}

/// Writes `~/rrs-wrapper`, which logs its arguments and runs rrsreadline, and
/// returns the path of the log. Use it with `set -g _rrsreadline_bin
/// ~/rrs-wrapper`.
fn install_logging_wrapper(session: &ShellSession) -> PathBuf {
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
    log
}

fn calls(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn fish_can_render_navigate_and_accept_a_suggestion() {
    require_fish!();
    let mut session = start_fish(&["git status", "git branch", "git log"]);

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
    let rows = session.screen();
    assert!(
        prompt_without_list(&rows, "git status"),
        "expected the list to stay hidden after accepting, screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        session.cursor().1 as usize,
        rows[prompt_row(&rows, "git status").unwrap()].len(),
        "expected the cursor at the end of the accepted line"
    );
}

#[test]
fn fish_accepted_suggestion_hides_the_list_until_the_line_changes() {
    require_fish!();
    let mut session = start_fish(&["git status", "git log --oneline", "git log"]);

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

    // Enter on a highlighted item accepts it without running it.
    session.send(b"\r");
    session.wait_for_screen(
        "Enter to accept the item without a list",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "git log"),
    );
    session.settle();
    assert!(
        prompt_without_list(&session.screen(), "git log"),
        "expected the list to stay hidden while the line is unchanged, screen:\n{}",
        session.screen_text()
    );

    // Moving the cursor does not change the line.
    session.send_and_settle(LEFT);
    session.send_and_settle(RIGHT);
    assert!(
        prompt_without_list(&session.screen(), "git log"),
        "expected cursor movement to keep the list hidden, screen:\n{}",
        session.screen_text()
    );

    // Editing the line brings the list back for the new text.
    session.send(BACKSPACE);
    session.wait_for_screen(
        "Backspace to show suggestions for the edited text",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "git lo", &["git log", "git log --oneline"]),
    );
    session.send(b"x");
    session.wait_for_screen("no suggestions for git lox", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git lox")
    });
    session.send(BACKSPACE);
    session.send(b"g");
    session.wait_for_screen("the list for the new text", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git log", &["git log --oneline"])
    });
}

#[test]
fn fish_executing_a_command_removes_the_list_before_its_output() {
    require_fish!();
    let mut session = start_fish(&[
        "echo RRS_OUTPUT_MARKER --first-suggestion",
        "echo RRS_OUTPUT_MARKER --second-suggestion",
    ]);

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

    // Enter with nothing highlighted runs the typed line.
    session.send(b"\r");
    let rows = session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_OUTPUT_MARKER") && prompt_without_list(rows, "")
    });
    session.settle();
    assert_eq!(
        rows,
        session.screen(),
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
    assert_eq!(
        rows[prompt + 2],
        "$",
        "expected the next prompt right after the output, screen:\n{}",
        rows.join("\n")
    );
    assert_no_row_contains(&session, "-suggestion");

    // Fish writes its history right away: the command is suggested next.
    session.send(b"echo RRS_OUT");
    session.wait_for_screen("the command just run", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "echo RRS_OUT").is_some_and(|prompt| {
            rows_below(rows, prompt).first().map(String::as_str) == Some("echo RRS_OUTPUT_MARKER")
        })
    });
}

#[test]
fn fish_command_executed_after_accepting_a_suggestion_leaves_no_list() {
    require_fish!();
    let mut session = start_fish(&["echo RRS_ACCEPTED_MARKER", "echo RRS_OTHER_ENTRY"]);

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

    // A second Enter runs the accepted command.
    session.send(b"\r");
    let rows = session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_ACCEPTED_MARKER") && prompt_without_list(rows, "")
    });
    let prompt = prompt_row(&rows, "echo RRS_ACCEPTED_MARKER").unwrap();
    assert_eq!(rows[prompt + 1], "RRS_ACCEPTED_MARKER");
    assert_eq!(rows[prompt + 2], "$");
    session.settle();
    assert_no_row_contains(&session, "RRS_OTHER_ENTRY");
}

#[test]
fn fish_ctrl_c_and_empty_enter_leave_no_list() {
    require_fish!();
    let mut session = start_fish(&["git status", "git log"]);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });

    // Fish 4 clears the line in place (older 4.x releases start a new one).
    session.send(b"\x03");
    session.wait_for_screen(
        "Ctrl-C to clear the line and the list",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "") && !rows.iter().any(|row| row.trim() == "git log"),
    );
    session.settle();
    let rows = session.screen();
    assert!(
        prompt_without_list(&rows, "") && !rows.iter().any(|row| row.contains("git status")),
        "expected only an empty prompt after Ctrl-C, screen:\n{}",
        rows.join("\n")
    );

    session.send(b"git");
    session.wait_for_screen("the list again", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.send(b"\x03");
    session.wait_for_screen("Ctrl-C to clear the line", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "")
    });
    session.settle();

    let before = prompt_row(&session.screen(), "").unwrap();
    session.send(b"\r");
    session.wait_for_screen(
        "empty Enter to show a new prompt",
        DEFAULT_TIMEOUT,
        |rows| prompt_without_list(rows, "") && prompt_row(rows, "") == Some(before + 1),
    );
    session.settle();
    assert!(prompt_without_list(&session.screen(), ""));
    assert_no_row_contains(&session, "git log");
}

#[test]
fn fish_does_not_rerun_the_binary_while_the_query_is_unchanged() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["git status", "git log"]),
        "",
        "set -g _rrsreadline_bin ~/rrs-wrapper",
    );
    let log = install_logging_wrapper(&session);

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.settle();
    let typed = calls(&log);
    let history = session.home().join(".local/share/fish/fish_history");
    assert_eq!(
        typed.last().cloned(),
        Some(format!(
            "suggest --shell fish --history-file {} --null --display-width 117 -- git",
            history.display()
        )),
        "expected the history file, protocol v2 options and `--`, calls: {typed:?}"
    );

    for keys in [DOWN, DOWN, UP, DOWN] {
        session.send_and_settle(keys);
    }
    assert!(
        prompt_with_list(&session.screen(), "git", &["git log", "❯ git status"]),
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
fn fish_reads_the_history_session_from_fish_history() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["echo RRS_DEFAULT_SESSION"]).history(
            ".local/share/fish/rrs_history",
            fish_history(&["echo RRS_CUSTOM_SESSION"]),
        ),
        "set -g fish_history rrs",
        "",
    );

    session.send(b"echo RRS_");
    session.wait_for_screen(
        "suggestions from the rrs session",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "echo RRS_", &["echo RRS_CUSTOM_SESSION"]),
    );
}

#[test]
fn fish_escape_hides_the_list_and_up_keeps_the_previous_binding() {
    require_fish!();
    // A user binding for Up keeps working while the list is hidden.
    let mut session = start_fish_with(
        fish_options(&[
            "git status",
            "echo RRS_NOT_A_PREFIX_MATCH",
            "git log",
            "git diff",
        ]),
        "bind up history-prefix-search-backward",
        "",
    );

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git diff", "git log", "git status"])
    });
    session.send(b"\x1b");
    session.wait_for_screen("Escape to hide the list", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git")
    });
    session.settle();

    // history-prefix-search-backward only visits entries starting with `git`.
    for expected in ["git diff", "git log", "git status"] {
        session.send(UP);
        session.wait_for_screen(
            &format!("Up to recall {expected:?} by prefix"),
            DEFAULT_TIMEOUT,
            |rows| prompt_without_list(rows, expected),
        );
        session.settle();
    }
    assert_no_row_contains(&session, "❯");
}

#[test]
fn fish_up_uses_native_history_without_a_list() {
    require_fish!();
    let mut session = start_fish(&["echo RRS_OLDER", "echo RRS_NEWER"]);

    session.send(UP);
    session.wait_for_screen("Up to recall the newest command", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "echo RRS_NEWER")
    });
    session.send(UP);
    session.wait_for_screen("Up to recall an older command", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "echo RRS_OLDER")
    });
    session.settle();
    assert!(prompt_without_list(&session.screen(), "echo RRS_OLDER"));
}

#[test]
fn fish_preserves_native_tab_completion() {
    require_fish!();
    let mut session = start_fish(&["git status"]);

    session.send_and_settle(b"echo ~/rrsreadline_tab_");
    session.send(b"\t");
    session.wait_for_screen("native path completion", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "echo ~/rrsreadline_tab_target")
    });
}

#[test]
fn fish_keeps_user_bindings_running() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["echo RRS_USER_BINDING_OUTPUT"]),
        "bind ctrl-x 'commandline -i \"echo RRS_USER\"'",
        "",
    );

    // The user's binding runs, and the list follows the line it edited.
    session.send(b"\x18");
    session.wait_for_screen("the user binding and the list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo RRS_USER", &["echo RRS_USER_BINDING_OUTPUT"])
    });
}

#[test]
fn fish_vi_insert_mode_navigates_and_accepts() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["git status", "git log"]),
        "set -g fish_key_bindings fish_vi_key_bindings",
        "",
    );

    session.send(b"git");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["git log", "git status"])
    });
    session.send(DOWN);
    session.wait_for_screen("Down in insert mode", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git", &["❯ git log", "git status"])
    });
    session.send(b"\r");
    session.wait_for_screen("Enter to accept in insert mode", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git log")
    });

    // Escape switches to normal mode, where the list stays hidden.
    session.send_and_settle(BACKSPACE);
    session.wait_for_screen("the list again", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "git lo", &["git log"])
    });
    session.send(b"\x1b");
    session.wait_for_screen("normal mode without a list", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git lo")
    });
    session.send_and_settle(b"x");
    assert!(
        prompt_without_list(&session.screen(), "git l"),
        "screen:\n{}",
        session.screen_text()
    );
}

#[test]
fn fish_uses_ascii_renderings_outside_utf8_locales() {
    require_fish!();
    let long = format!("echo {}", "x".repeat(60));
    let mut session = start_fish_with(
        fish_options(&["echo a\\necho b", &long])
            .env("LANG", "C")
            .window_size(24, 40),
        "",
        "",
    );

    // 37 columns: 34 characters and `...`.
    let truncated = format!("{}...", &long[..34]);
    session.send(b"echo");
    session.wait_for_screen("ASCII renderings", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo", &[&truncated, "echo a \\n echo b"])
    });
    session.clear();
    session.send(DOWN);
    let highlighted = format!("> {truncated}");
    session.wait_for_screen("an ASCII highlight marker", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo", &[&highlighted, "echo a \\n echo b"])
    });
    assert!(!session.output().contains('❯'));
    assert!(!session.output().contains('…'));
}

#[test]
fn fish_long_suggestions_are_truncated_to_the_window_width() {
    require_fish!();
    let ascii = format!("echo {}", "abcdefghij".repeat(12));
    let cjk = format!("echo {}", "漢字テスト".repeat(6));
    let mut session = start_fish_with(fish_options(&[&ascii, &cjk]).window_size(24, 40), "", "");

    // 40 columns: the marker takes 2 and the last one stays free, so each
    // item is rendered in 37 columns: 36 of text and the ellipsis.
    let ascii_row = format!("{}…", &ascii[..36]);
    let cjk_row = format!("echo {}…", "漢字テスト".repeat(3));

    session.send(b"echo");
    let rows = session.wait_for_screen("truncated suggestions", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo", &[&cjk_row, &ascii_row])
    });
    let prompt = prompt_row(&rows, "echo").unwrap();
    for row in &rows[prompt + 1..prompt + 3] {
        let width = unicode_width::UnicodeWidthStr::width(row.as_str());
        assert!(
            width < 40,
            "{row:?} is {width} columns wide, screen:\n{}",
            rows.join("\n")
        );
    }

    session.send(UP);
    let highlighted = format!("❯ {ascii_row}");
    session.wait_for_screen("the long item highlighted", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "echo", &[&cjk_row, &highlighted])
    });

    // Accepting inserts the whole command, not its rendering.
    session.send(b"\t");
    session.wait_for_screen("the full command in the line", DEFAULT_TIMEOUT, |rows| {
        let text = rows.concat();
        text.contains(&format!("$ {ascii}")) && !text.contains('…')
    });
    session.send(b"\r");
    session.wait_for_screen("the command output", DEFAULT_TIMEOUT, |rows| {
        rows.concat().contains(&format!("{ascii}{}", &ascii[5..])) && prompt_without_list(rows, "")
    });
}

#[test]
fn fish_list_is_limited_to_the_rows_below_the_prompt() {
    require_fish!();
    let history: Vec<String> = (1..=12).map(|n| format!("echo RRS_ROW_{n:02}")).collect();
    let history: Vec<&str> = history.iter().map(String::as_str).collect();
    let mut session = start_fish_with(
        fish_options(&history)
            .config("max_suggestions = 10\n")
            .window_size(8, 120),
        "",
        "",
    );
    let items = |newest: u32, highlighted: Option<usize>| -> Vec<String> {
        (newest - 6..=newest)
            .rev()
            .enumerate()
            .map(|(index, n)| {
                let marker = if highlighted == Some(index) {
                    "❯ "
                } else {
                    ""
                };
                format!("{marker}echo RRS_ROW_{n:02}")
            })
            .collect()
    };

    // Ten suggestions, but only the seven rows below the prompt are used.
    session.send(b"echo RRS_ROW");
    let expected = items(12, None);
    session.wait_for_screen("seven rows of suggestions", DEFAULT_TIMEOUT, |rows| {
        list_fills_the_screen(rows, "echo RRS_ROW", &expected)
    });

    // Up wraps to the oldest item, scrolling the list to keep it visible.
    session.send(UP);
    let expected = items(9, Some(6));
    session.wait_for_screen(
        "the list scrolled to the oldest item",
        DEFAULT_TIMEOUT,
        |rows| list_fills_the_screen(rows, "echo RRS_ROW", &expected),
    );
    session.send(DOWN);
    let expected = items(12, Some(0));
    session.wait_for_screen(
        "the list scrolled back to the top",
        DEFAULT_TIMEOUT,
        |rows| list_fills_the_screen(rows, "echo RRS_ROW", &expected),
    );
}

#[test]
fn fish_list_height_accounts_for_multiline_prompts() {
    require_fish!();
    let history: Vec<String> = (1..=12).map(|n| format!("echo RRS_ROW_{n:02}")).collect();
    let history: Vec<&str> = history.iter().map(String::as_str).collect();
    let mut session = start_fish_with(
        fish_options(&history).window_size(8, 120),
        "",
        "function fish_prompt; set_color blue; printf '[rrs top line]\\n'; set_color normal; printf '$ '; end",
    );

    // Two prompt rows leave six for the list.
    session.send(b"echo RRS_ROW");
    let expected: Vec<String> = (7..=12)
        .rev()
        .map(|n| format!("echo RRS_ROW_{n:02}"))
        .collect();
    session.wait_for_screen("six rows of suggestions", DEFAULT_TIMEOUT, |rows| {
        list_fills_the_screen(rows, "echo RRS_ROW", &expected) && rows[0] == "[rrs top line]"
    });
}

#[test]
fn fish_suggests_and_runs_multiline_commands() {
    require_fish!();
    let mut session = start_fish(&[
        "echo RRS_BEFORE",
        "for i in 1 2 3\\n    echo RRS_LOOP_$i\\nend",
    ]);
    let rendering = "for i in 1 2 3 ↵     echo RRS_LOOP_$i ↵ end";

    session.send(b"for i");
    session.wait_for_screen(
        "the multi-line command on one row",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "for i", &[rendering]),
    );
    session.send(DOWN);
    let highlighted = format!("❯ {rendering}");
    session.wait_for_screen(
        "the multi-line command highlighted",
        DEFAULT_TIMEOUT,
        |rows| prompt_with_list(rows, "for i", &[&highlighted]),
    );

    session.send(b"\r");
    session.wait_for_screen(
        "a multi-line command line without a list",
        DEFAULT_TIMEOUT,
        |rows| {
            prompt_row(rows, "for i in 1 2 3").is_some_and(|prompt| {
                rows_below(rows, prompt) == ["echo RRS_LOOP_$i", "end"]
                    && rows.iter().rposition(|row| !row.is_empty()) == Some(prompt + 2)
            })
        },
    );
    session.settle();
    assert_no_row_contains(&session, "↵");

    session.send(b"\r");
    let rows = session.wait_for_screen("the loop output", DEFAULT_TIMEOUT, |rows| {
        rows.iter().any(|row| row == "RRS_LOOP_3") && prompt_without_list(rows, "")
    });
    let prompt = prompt_row(&rows, "for i in 1 2 3").unwrap();
    let below: Vec<&str> = rows[prompt + 1..prompt + 6]
        .iter()
        .map(|row| row.trim())
        .collect();
    assert_eq!(
        below,
        [
            "echo RRS_LOOP_$i",
            "end",
            "RRS_LOOP_1",
            "RRS_LOOP_2",
            "RRS_LOOP_3"
        ],
        "screen:\n{}",
        rows.join("\n")
    );
    assert_eq!(rows[prompt + 6], "$", "screen:\n{}", rows.join("\n"));
    session.settle();
    assert_no_row_contains(&session, "↵");
}

#[test]
fn fish_fuzzy_matching_suggests_subsequences() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["git status", "git checkout main", "ls -la"])
            .config("matching = \"fuzzy\"\n"),
        "",
        "",
    );

    session.send(b"gco");
    session.wait_for_screen("a fuzzy suggestion", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "gco", &["git checkout main"])
    });
    session.send(DOWN);
    session.send(b"\t");
    session.wait_for_screen("the fuzzy suggestion accepted", DEFAULT_TIMEOUT, |rows| {
        prompt_without_list(rows, "git checkout main")
    });
}

#[test]
fn fish_list_does_not_overlap_the_completion_pager() {
    require_fish!();
    let mut session = start_fish_with(
        fish_options(&["ls Documents", "ls Downloads"])
            .dir("Desktop")
            .dir("Documents")
            .dir("Downloads"),
        "",
        "",
    );

    session.send(b"ls D");
    session.wait_for_screen("the suggestion list", DEFAULT_TIMEOUT, |rows| {
        prompt_with_list(rows, "ls D", &["ls Downloads", "ls Documents"])
    });
    // Tab with nothing highlighted opens fish's pager in place of the list.
    session.send(b"\t");
    session.wait_for_screen("the completion pager", DEFAULT_TIMEOUT, |rows| {
        prompt_row(rows, "ls D")
            .is_some_and(|prompt| rows_below(rows, prompt) == ["Desktop/  Documents/  Downloads/"])
    });
    session.settle();
    assert_no_row_contains(&session, "ls Downloads");
}
