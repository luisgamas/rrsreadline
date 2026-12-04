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
    let output = home.run(&["suggest", "--shell", "fish", "git"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unsupported shell `fish`"));
    assert_eq!(stdout(&output), "");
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
        "max_suggestions = 1\nmatching = \"fuzzy\"\n",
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
    assert!(text.contains("suggest [--shell zsh|bash] [--history-file PATH] [--] <query...>"));
    assert!(text.contains("doctor [--shell zsh|bash] [--history-file PATH]"));
}
