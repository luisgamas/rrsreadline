//! End-to-end tests for the `rrsreadline` command-line contract, run against
//! a fake HOME so the user's real history and configuration are never read.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct FakeHome {
    path: PathBuf,
}

impl FakeHome {
    fn new() -> Self {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rrsreadline-cli-test-{}-{}-{suffix}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create fake HOME");
        Self { path }
    }

    fn write(&self, relative: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent directory"))
            .expect("create parent directory");
        std::fs::write(&path, contents).expect("write fixture");
        path
    }

    fn config(&self, contents: &str) {
        self.write(".config/rrsreadline/config.toml", contents);
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rrsreadline"));
        command
            .env("HOME", &self.path)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env("LANG", "en_US.UTF-8")
            .env_remove("LC_ALL")
            .env_remove("LC_CTYPE")
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run rrsreadline")
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for FakeHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn invalid_utf8_lines_do_not_hide_the_rest_of_the_history() {
    let home = FakeHome::new();
    home.write(
        ".zsh_history",
        b": 1710000000:0;git status\ngit \xff\xfe broken\ngit log\n".as_slice(),
    );
    let output = home.run(&["suggest", "git"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "git log\ngit status\n");
    assert_eq!(stderr(&output), "");
}

#[test]
fn zsh_metafied_entries_are_decoded() {
    let home = FakeHome::new();
    // "echo ă": U+0103 is C4 83 in UTF-8 and Zsh stores 0x83 as Meta, 0xA3.
    home.write(".zsh_history", b"echo \xc4\x83\xa3\n".as_slice());
    let output = home.run(&["suggest", "echo"]);
    assert_eq!(stdout(&output), "echo \u{0103}\n");
}

#[test]
fn multiline_entries_and_the_query_itself_are_not_printed() {
    let home = FakeHome::new();
    home.write(
        ".zsh_history",
        ": 1:0;for i in 1 2; do\\\n  echo $i\\\ndone\nfor\nfor x in a; do :; done\n",
    );
    let output = home.run(&["suggest", "--shell", "zsh", "--", "for"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), "for x in a; do :; done\n");
    let output = home.run(&["suggest", "echo"]);
    assert_eq!(stdout(&output), "");
}

#[test]
fn bash_history_skips_timestamp_lines() {
    let home = FakeHome::new();
    home.write(
        ".bash_history",
        "#1710000000\nmake build\n#1710000001\nmake test\n",
    );
    let output = home.run(&["suggest", "--shell", "bash", "#17"]);
    assert_eq!(stdout(&output), "");
    let output = home.run(&["suggest", "--shell", "bash", "make"]);
    assert_eq!(stdout(&output), "make test\nmake build\n");
}

/// As Bash writes it with `shopt -s cmdhist lithist` and `HISTTIMEFORMAT`:
/// every line up to the next timestamp belongs to the same command.
const BASH_LITHIST_HISTORY: &str = "#1710000000\nfor i in 1 2; do\n  echo $i\ndone\n#1710000001\nfor x in a; do :; done\n#1710000002\ncat <<X\na\n\nX\n\n#1710000003\nls\n";

#[test]
fn bash_timestamped_multiline_entries() {
    let home = FakeHome::new();
    home.write(".bash_history", BASH_LITHIST_HISTORY);
    let output = home.run(&["suggest", "--shell", "bash", "--null", "--", "for"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        null_records(&output),
        vec![
            "for x in a; do :; done",
            "for i in 1 2; do\n  echo $i\ndone"
        ]
    );
    let output = home.run(&["suggest", "--shell", "bash", "--null", "--", "cat"]);
    assert_eq!(null_records(&output), vec!["cat <<X\na\n\nX"]);
    // The line protocol skips multi-line entries.
    let output = home.run(&["suggest", "--shell", "bash", "--", "for"]);
    assert_eq!(stdout(&output), "for x in a; do :; done\n");
    let output = home.run(&["suggest", "--shell", "bash", "--", "echo"]);
    assert_eq!(stdout(&output), "");
    let output = home.run(&[
        "suggest",
        "--shell",
        "bash",
        "--null",
        "--display-width",
        "80",
        "--",
        "for",
    ]);
    assert_eq!(
        null_records(&output),
        vec![
            "for x in a; do :; done\x1ffor x in a; do :; done",
            "for i in 1 2; do\n  echo $i\ndone\x1ffor i in 1 2; do ↵   echo $i ↵ done",
        ]
    );
    let output = home.run(&["doctor", "--shell", "bash"]);
    let text = stdout(&output);
    assert!(text.contains("4 entries"), "{text}");
    assert!(text.contains("2 multi-line entries"), "{text}");
}

#[test]
fn bash_history_without_timestamps_is_one_line_per_entry() {
    // Without timestamps, the lines of a multi-line command cannot be told
    // apart from separate commands; a file that does not start with a
    // timestamp is read like that even if it has timestamps later, as Bash
    // itself reads it.
    let home = FakeHome::new();
    home.write(
        ".bash_history",
        "for i in 1 2; do\n  echo $i\ndone\n#1710000000\nfor x in a; do\n:\ndone\n",
    );
    let output = home.run(&["suggest", "--shell", "bash", "--null", "--", "for"]);
    assert_eq!(
        null_records(&output),
        vec!["for x in a; do", "for i in 1 2; do"]
    );
    let output = home.run(&["suggest", "--shell", "bash", "--", "do"]);
    assert_eq!(stdout(&output), "done\n");
}

#[test]
fn history_file_precedence() {
    let home = FakeHome::new();
    home.write(".zsh_history", "echo default\n");
    let histfile = home.write("custom/histfile", "echo histfile\n");
    home.write("configured_history", "echo configured\n");
    let histfile = histfile.to_str().expect("UTF-8 path");

    let output = home.run(&["suggest", "--history-file", histfile, "echo"]);
    assert_eq!(stdout(&output), "echo histfile\n");

    let output = home.run(&["suggest", "--history-file", "", "echo"]);
    assert_eq!(stdout(&output), "echo default\n");

    let output = home.run(&["suggest", "--history-file", "~/custom/histfile", "echo"]);
    assert_eq!(stdout(&output), "echo histfile\n");

    home.config("history_file = \"~/configured_history\"\n");
    let output = home.run(&["suggest", "--history-file", histfile, "--", "echo"]);
    assert_eq!(stdout(&output), "echo configured\n");
}

#[test]
fn missing_history_prints_nothing_and_succeeds() {
    let home = FakeHome::new();
    for shell in ["zsh", "bash"] {
        let output = home.run(&["suggest", "--shell", shell, "git"]);
        assert!(output.status.success());
        assert_eq!(stdout(&output), "");
        assert_eq!(stderr(&output), "");
    }
}

#[test]
fn unreadable_history_is_an_error() {
    let home = FakeHome::new();
    let directory = home.path().to_str().expect("UTF-8 path").to_owned();
    let output = home.run(&["suggest", "--history-file", &directory, "git"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("cannot read history file"));
}

#[test]
fn unknown_shell_is_a_usage_error() {
    let home = FakeHome::new();
    let output = home.run(&["suggest", "--shell", "tcsh", "git"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unsupported shell `tcsh`"));
    assert_eq!(stdout(&output), "");

    let output = home.run(&["init", "tcsh"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unsupported shell `tcsh`"));
    assert_eq!(stdout(&output), "");
}

#[test]
fn init_prints_a_script_for_every_shell() {
    let home = FakeHome::new();
    for shell in ["zsh", "bash", "fish"] {
        let output = home.run(&["init", shell]);
        assert_eq!(output.status.code(), Some(0), "init {shell}");
        assert!(stdout(&output).contains(&format!("rrsreadline init {shell}")));
    }
}

#[test]
fn query_is_joined_and_double_dash_ends_flags() {
    let home = FakeHome::new();
    home.write(".zsh_history", "--shell bash later\nls -la /tmp\n");
    let output = home.run(&["suggest", "--", "--shell", "bash"]);
    assert_eq!(stdout(&output), "--shell bash later\n");
    let output = home.run(&["suggest", "ls", "-la"]);
    assert_eq!(stdout(&output), "ls -la /tmp\n");
}

#[test]
fn config_is_read_from_xdg_config_home_and_is_lenient() {
    let home = FakeHome::new();
    home.write(".zsh_history", "git a\ngit b\ngit c\n");
    home.config("max_suggestions = 2\n");
    home.write(
        "xdg/rrsreadline/config.toml",
        "max_suggestions = 1\nmatching = \"regex\"\n",
    );

    let output = home.run(&["suggest", "git"]);
    assert_eq!(stdout(&output), "git c\ngit b\n");

    let output = home
        .command(&["suggest", "git"])
        .env("XDG_CONFIG_HOME", home.path().join("xdg"))
        .output()
        .expect("run rrsreadline");
    assert!(output.status.success());
    assert_eq!(stdout(&output), "git c\n");
    assert_eq!(stderr(&output), "");

    // Without a file under XDG_CONFIG_HOME, ~/.config is still used.
    let output = home
        .command(&["suggest", "git"])
        .env("XDG_CONFIG_HOME", home.path().join("empty-xdg"))
        .output()
        .expect("run rrsreadline");
    assert_eq!(stdout(&output), "git c\ngit b\n");
}

#[test]
fn doctor_reports_a_healthy_setup() {
    let home = FakeHome::new();
    home.write(
        ".zsh_history",
        b"git status\ngit \xff\ngit log\n".as_slice(),
    );
    home.config("max_suggestions = 3\nunknown = true\n");
    let output = home.run(&["doctor", "--shell", "zsh"]);
    let text = stdout(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")));
    assert!(text.contains(".config/rrsreadline/config.toml"));
    assert!(text.contains("unknown key `unknown`"));
    assert!(text.contains("max_suggestions = 3"));
    assert!(text.contains(".zsh_history"));
    assert!(text.contains("2 entries"));
    assert!(text.contains("LANG=en_US.UTF-8 (UTF-8)"));
    assert!(text.contains("status: ok"));
}

#[test]
fn doctor_fails_on_missing_history_and_invalid_config() {
    let home = FakeHome::new();
    home.config("matching = \n");
    let output = home.run(&["doctor", "--shell", "bash", "--history-file", "~/nope"]);
    let text = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.contains("TOML syntax error"));
    assert!(text.contains("/nope"));
    assert!(text.contains("error: not found"));
    assert!(text.contains("status: 2 error(s)"));
}

#[test]
fn help_documents_the_commands() {
    let home = FakeHome::new();
    let output = home.run(&["--help"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains(
        "suggest [--shell zsh|bash|fish] [--history-file PATH] [--null] [--display-width N] [--] <query...>"
    ));
    assert!(text.contains("doctor [--shell zsh|bash|fish] [--history-file PATH]"));
    assert!(text.contains("--null"));
    assert!(text.contains("--display-width N"));
}

/// Splits `--null` output into records, checking that every record is
/// terminated.
fn null_records(output: &Output) -> Vec<String> {
    let text = stdout(output);
    if text.is_empty() {
        return Vec::new();
    }
    let body = text.strip_suffix('\0').expect("NUL-terminated output");
    body.split('\0').map(str::to_owned).collect()
}

const MULTILINE_HISTORY: &str =
    ": 1:0;for i in 1 2; do\\\n  echo $i\\\ndone\n: 2:0;for x in a; do :; done\n: 3:0;ls\n";

#[test]
fn legacy_forms_are_unchanged() {
    let home = FakeHome::new();
    home.write(".zsh_history", MULTILINE_HISTORY);
    for args in [
        &["suggest", "for"][..],
        &["suggest", "--shell", "zsh", "for"],
        &[
            "suggest",
            "--shell",
            "zsh",
            "--history-file",
            "",
            "--",
            "for",
        ],
    ] {
        let output = home.run(args);
        assert!(output.status.success(), "{args:?}");
        assert_eq!(stdout(&output), "for x in a; do :; done\n", "{args:?}");
    }
}

#[test]
fn null_mode_includes_multiline_entries() {
    let home = FakeHome::new();
    home.write(".zsh_history", MULTILINE_HISTORY);
    let output = home.run(&["suggest", "--null", "--", "for"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        null_records(&output),
        vec![
            "for x in a; do :; done",
            "for i in 1 2; do\n  echo $i\ndone"
        ]
    );
    // The limit applies to what is printed.
    home.config("max_suggestions = 1\n");
    let output = home.run(&["suggest", "--null", "--", "echo"]);
    assert_eq!(stdout(&output), "");
    home.config("max_suggestions = 1\nmatching = \"contains\"\n");
    let output = home.run(&["suggest", "--null", "--", "echo"]);
    assert_eq!(
        null_records(&output),
        vec!["for i in 1 2; do\n  echo $i\ndone"]
    );
}

#[test]
fn display_width_appends_a_terminal_safe_rendering() {
    let home = FakeHome::new();
    home.write(
        ".zsh_history",
        "echo 漢字 and more\nprintf 'a\tb'\necho ñandú\n",
    );
    let output = home.run(&["suggest", "--display-width", "10", "--", "e"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "echo ñandú\x1fecho ñandú\necho 漢字 and more\x1fecho 漢字…\n"
    );
    let output = home.run(&["suggest", "--display-width=7", "--", "printf"]);
    assert_eq!(stdout(&output), "printf 'a\tb'\x1fprintf…\n");
    let output = home.run(&["suggest", "--display-width", "40", "printf"]);
    assert_eq!(stdout(&output), "printf 'a\tb'\x1fprintf 'a b'\n");
}

#[test]
fn display_width_with_null_renders_newlines() {
    let home = FakeHome::new();
    home.write(".zsh_history", MULTILINE_HISTORY);
    let output = home.run(&["suggest", "--null", "--display-width", "80", "--", "for"]);
    assert_eq!(
        null_records(&output),
        vec![
            "for x in a; do :; done\x1ffor x in a; do :; done",
            "for i in 1 2; do\n  echo $i\ndone\x1ffor i in 1 2; do ↵   echo $i ↵ done",
        ]
    );
    // Without --null, multi-line entries are still skipped.
    let output = home.run(&["suggest", "--display-width", "80", "--", "for"]);
    assert_eq!(
        stdout(&output),
        "for x in a; do :; done\x1ffor x in a; do :; done\n"
    );
}

#[test]
fn display_uses_ascii_replacements_outside_utf8_locales() {
    let home = FakeHome::new();
    home.write(".zsh_history", MULTILINE_HISTORY);
    let output = home
        .command(&["suggest", "--null", "--display-width", "20", "--", "for i"])
        .env("LC_ALL", "C")
        .output()
        .expect("run rrsreadline");
    assert_eq!(
        null_records(&output),
        vec!["for i in 1 2; do\n  echo $i\ndone\x1ffor i in 1 2; do ..."]
    );
    let output = home
        .command(&["suggest", "--null", "--display-width", "80", "--", "for i"])
        .env("LANG", "C")
        .output()
        .expect("run rrsreadline");
    assert_eq!(
        null_records(&output),
        vec!["for i in 1 2; do\n  echo $i\ndone\x1ffor i in 1 2; do \\n   echo $i \\n done"]
    );
}

#[test]
fn unrepresentable_entries_are_skipped() {
    let home = FakeHome::new();
    // NUL is stored metafied by Zsh (Meta, 0x20); 0x1F is a plain byte.
    home.write(
        ".zsh_history",
        b"echo ok\necho a\x83\x20b\necho unit\x1fsep\n".as_slice(),
    );
    let output = home.run(&["suggest", "echo"]);
    assert_eq!(stdout(&output), "echo ok\n");
    let output = home.run(&["suggest", "--display-width", "20", "echo"]);
    assert_eq!(stdout(&output), "echo ok\x1fecho ok\n");
    let output = home.run(&["suggest", "--null", "echo"]);
    assert_eq!(null_records(&output), vec!["echo ok"]);
}

#[test]
fn invalid_protocol_flags_are_usage_errors() {
    let home = FakeHome::new();
    for args in [
        &["suggest", "--display-width", "0", "git"][..],
        &["suggest", "--display-width", "wide", "git"],
        &["suggest", "--display-width"],
        &["suggest", "--null=yes", "git"],
        &["doctor", "--null"],
    ] {
        let output = home.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout(&output), "", "{args:?}");
    }
}

const FISH_HISTORY: &str = "- cmd: git status\n  when: 1700000000\n- cmd: echo 'a\\nb' \\\\ c\n  when: 1700000001\n  paths:\n    - /tmp\nnot a record\n- cmd: git log\n  when: 1700000002\n";

#[test]
fn fish_history_is_supported() {
    let home = FakeHome::new();
    let path = home.write("fish/custom_history", FISH_HISTORY);
    let path = path.to_str().expect("UTF-8 path");
    let output = home.run(&[
        "suggest",
        "--shell",
        "fish",
        "--history-file",
        path,
        "--",
        "git",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "git log\ngit status\n");
    // `\n` and `\\` are unescaped: a multi-line command with a backslash.
    let output = home.run(&[
        "suggest",
        "--shell",
        "fish",
        "--history-file",
        path,
        "--null",
        "--",
        "echo",
    ]);
    assert_eq!(null_records(&output), vec!["echo 'a\nb' \\ c"]);
    let output = home.run(&["suggest", "--shell", "fish", "--history-file", path, "echo"]);
    assert_eq!(stdout(&output), "");
}

#[test]
fn fish_default_history_follows_xdg_data_home() {
    let home = FakeHome::new();
    home.write(".local/share/fish/fish_history", "- cmd: echo fallback\n");
    home.write("data/fish/fish_history", "- cmd: echo xdg\n");
    let output = home.run(&["suggest", "--shell", "fish", "echo"]);
    assert_eq!(stdout(&output), "echo fallback\n");
    let output = home
        .command(&["suggest", "--shell", "fish", "echo"])
        .env("XDG_DATA_HOME", home.path().join("data"))
        .output()
        .expect("run rrsreadline");
    assert_eq!(stdout(&output), "echo xdg\n");
}

#[test]
fn doctor_supports_fish() {
    let home = FakeHome::new();
    home.write(".local/share/fish/fish_history", FISH_HISTORY);
    let output = home.run(&["doctor", "--shell", "fish"]);
    let text = stdout(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(text.contains("shell: fish (from --shell)"), "{text}");
    assert!(text.contains(".local/share/fish/fish_history"), "{text}");
    assert!(text.contains("3 entries"), "{text}");
    assert!(text.contains("1 multi-line entries"), "{text}");

    let output = home
        .command(&["doctor"])
        .env("SHELL", "/opt/homebrew/bin/fish")
        .output()
        .expect("run rrsreadline");
    let text = stdout(&output);
    assert!(text.contains("shell: fish (from $SHELL)"), "{text}");
    assert!(text.contains("status: ok"), "{text}");
}

#[test]
fn fuzzy_matching_is_configurable() {
    let home = FakeHome::new();
    home.write(
        ".zsh_history",
        "git status\ngit stash\ngrep -rn gs\ncargo test\n",
    );
    home.config("matching = \"fuzzy\"\n");
    let output = home.run(&["suggest", "gst"]);
    assert!(output.status.success(), "{}", stderr(&output));
    // Word-start matches rank first (newest first among equals); "cargo test"
    // matches g, s, t mid-word and ranks last although it is the newest.
    assert_eq!(stdout(&output), "git stash\ngit status\ncargo test\n");
    let output = home.run(&["doctor", "--shell", "zsh"]);
    assert!(stdout(&output).contains("matching = fuzzy"));
}

#[test]
fn long_histories_are_read_backwards_in_chunks() {
    // Large enough to need several chunks, with multi-line entries and
    // metafied bytes that may straddle chunk boundaries.
    let home = FakeHome::new();
    let mut file = Vec::new();
    let mut expected = Vec::new();
    for index in 0..40_000 {
        let command = match index % 7 {
            0 => format!("cmd {index} first\nsecond {index}"),
            3 => format!("cmd {index} \u{0103}"),
            _ => format!("cmd {index}"),
        };
        let stored = format!(": {index}:0;{}\n", command.replace('\n', "\\\n"));
        for byte in stored.bytes() {
            // Zsh metafies NUL and 0x83..=0xA2: Meta, then the byte ^ 0x20.
            if byte == 0 || (0x83..=0xa2).contains(&byte) {
                file.extend_from_slice(&[0x83, byte ^ 0x20]);
            } else {
                file.push(byte);
            }
        }
        expected.push(command);
    }
    expected.reverse();
    home.write(".zsh_history", &file);
    home.config("max_suggestions = 100000\n");
    let output = home.run(&["suggest", "--null", "--", "cmd"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let records = null_records(&output);
    assert_eq!(records.len(), expected.len());
    assert_eq!(records, expected);

    home.config("max_suggestions = 3\n");
    let output = home.run(&["suggest", "--", "cmd"]);
    // 39998 is multi-line, so the line protocol skips it.
    assert_eq!(stdout(&output), "cmd 39999\ncmd 39997\ncmd 39996\n");
}

#[test]
fn long_timestamped_bash_histories_are_read_backwards_in_chunks() {
    let home = FakeHome::new();
    let mut file = String::new();
    let mut expected = Vec::new();
    for index in 0..40_000 {
        let command = match index % 5 {
            0 => format!("cmd {index} first\n\n  second {index}"),
            2 => format!("cmd {index} # é"),
            _ => format!("cmd {index}"),
        };
        file.push_str(&format!("#{}\n{command}\n", 1_710_000_000 + index));
        expected.push(command);
    }
    expected.reverse();
    home.write(".bash_history", &file);
    home.config("max_suggestions = 100000\n");
    let output = home.run(&["suggest", "--shell", "bash", "--null", "--", "cmd"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(null_records(&output), expected);

    home.config("max_suggestions = 3\n");
    let output = home.run(&["suggest", "--shell", "bash", "--", "cmd"]);
    // Stops after the newest entries, which are single-line.
    assert_eq!(stdout(&output), "cmd 39999\ncmd 39998\ncmd 39997 # é\n");
}

#[test]
fn closed_stdout_is_not_an_error() {
    // The read end is closed before the process starts, so every write to
    // stdout fails with EPIPE, as with `rrsreadline doctor | head -1` once
    // `head` has exited.
    let home = FakeHome::new();
    home.write(".zsh_history", "git status\ngit log\n");
    for args in [
        &["doctor", "--shell", "zsh"][..],
        &["suggest", "git"],
        &["suggest", "--null", "--display-width", "5", "git"],
        &["--help"],
        &["--version"],
        &["init", "zsh"],
        &["init", "bash"],
    ] {
        let (reader, writer) = std::io::pipe().expect("create pipe");
        drop(reader);
        let output = home
            .command(args)
            .stdout(writer)
            .output()
            .expect("run rrsreadline");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        assert_eq!(stderr(&output), "", "{args:?}");
    }
}
