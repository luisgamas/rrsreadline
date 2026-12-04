//! Shared pseudo-terminal harness for the shell integration tests.
//!
//! Every integration test crate compiles this module separately, so a helper
//! that one crate does not use would otherwise trigger `dead_code` warnings.
//!
//! The harness starts a real shell inside `forkpty` with a disposable `HOME`
//! and records everything the shell writes to the terminal. Tests interact
//! with it through three primitives:
//!
//! - [`ShellSession::wait_for`] / [`ShellSession::wait_until`] poll the
//!   terminal until the accumulated output matches, failing with the full
//!   screen output after a timeout. Positive assertions should use these, so
//!   tests are as fast as the shell and tolerate slow CI runners.
//! - [`ShellSession::drain`] / [`ShellSession::settle`] read until the shell
//!   has been quiet for a short period. Use them before asserting that
//!   something does *not* appear.
//! - [`ShellSession::clear`] forgets the output collected so far, so each step
//!   of a scenario asserts only on what that step produced.
//!
//! Besides the raw byte stream, every byte is also fed to a `vt100` terminal
//! emulator. [`ShellSession::screen`] and [`ShellSession::wait_for_screen`]
//! assert on what a user would actually *see* (after cursor movement, line
//! clearing and redraws), which the raw stream cannot express — e.g. that no
//! suggestion lines remain visible after a command was executed.

#![cfg(unix)]
#![allow(dead_code, clippy::expect_used, clippy::unwrap_used)]

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::pty::{ForkptyResult, Winsize, forkpty};
use nix::sys::signal::{Signal, kill};
use nix::sys::wait::waitpid;
use nix::unistd::{Pid, execve, read, write};
use std::ffi::{CString, OsStr, OsString};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long positive expectations wait before failing.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the shell must stay silent before a step is considered finished.
pub const QUIET_PERIOD: Duration = Duration::from_millis(200);

/// Upper bound for a single drain, in case a shell never stops writing.
const MAX_DRAIN: Duration = Duration::from_secs(5);

/// A UTF-8 locale that is available on stock installations of the platform.
///
/// Without it, a parent environment that has no `LANG` makes Zsh run in the
/// C locale and render multibyte characters such as `❯` as escapes.
#[cfg(target_os = "macos")]
pub const DEFAULT_LOCALE: &str = "en_US.UTF-8";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_LOCALE: &str = "C.UTF-8";

/// Inherited variables that would make a session depend on the developer's
/// own shell setup. They are removed unless a test sets them explicitly.
const SCRUBBED_ENV: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "HISTFILE",
    "HISTSIZE",
    "HISTFILESIZE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "PROMPT_COMMAND",
    "PS1",
    "SAVEHIST",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "ZDOTDIR",
];

static SESSION_COUNTER: AtomicUsize = AtomicUsize::new(0);
static READY_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// An environment value, either literal or a path inside the fake `HOME`.
#[derive(Clone, Debug)]
enum EnvValue {
    Literal(OsString),
    InHome(PathBuf),
}

/// Describes how to start a [`ShellSession`].
#[derive(Clone, Debug)]
pub struct ShellOptions {
    argv: Vec<String>,
    history: Option<(PathBuf, String)>,
    config: Option<String>,
    files: Vec<(PathBuf, String)>,
    dirs: Vec<PathBuf>,
    env: Vec<(String, EnvValue)>,
    rows: u16,
    cols: u16,
}

impl ShellOptions {
    /// Starts `argv[0]` (resolved through `PATH`) with the given arguments.
    pub fn new<I, S>(argv: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let argv: Vec<String> = argv.into_iter().map(Into::into).collect();
        assert!(!argv.is_empty(), "the shell command line must not be empty");
        Self {
            argv,
            history: None,
            config: None,
            files: Vec::new(),
            dirs: Vec::new(),
            env: Vec::new(),
            rows: 40,
            cols: 120,
        }
    }

    /// An interactive Bash that skips every startup file.
    pub fn bash() -> Self {
        Self::new(["bash", "--norc", "--noprofile", "-i"])
    }

    /// An interactive Zsh that skips every startup file.
    pub fn zsh() -> Self {
        Self::new(["zsh", "-f"])
    }

    /// Writes `contents` to `name`, relative to the fake `HOME`.
    pub fn history(mut self, name: impl Into<PathBuf>, contents: impl Into<String>) -> Self {
        self.history = Some((name.into(), contents.into()));
        self
    }

    /// Writes `$HOME/.config/rrsreadline/config.toml`.
    pub fn config(mut self, contents: impl Into<String>) -> Self {
        self.config = Some(contents.into());
        self
    }

    /// Writes an extra file relative to the fake `HOME`.
    pub fn file(mut self, path: impl Into<PathBuf>, contents: impl Into<String>) -> Self {
        self.files.push((path.into(), contents.into()));
        self
    }

    /// Creates an extra directory relative to the fake `HOME`.
    pub fn dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.dirs.push(path.into());
        self
    }

    /// Sets an environment variable in the shell. This overrides the
    /// harness defaults (`HOME`, `TERM`, `LANG`).
    pub fn env(mut self, key: impl Into<String>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), EnvValue::Literal(value.into())));
        self
    }

    /// Sets an environment variable to a path inside the fake `HOME`, for
    /// example `HISTFILE` or `XDG_CONFIG_HOME`.
    pub fn env_in_home(mut self, key: impl Into<String>, relative: impl Into<PathBuf>) -> Self {
        self.env
            .push((key.into(), EnvValue::InHome(relative.into())));
        self
    }

    /// Sets the terminal size reported to the shell.
    pub fn window_size(mut self, rows: u16, cols: u16) -> Self {
        self.rows = rows;
        self.cols = cols;
        self
    }

    /// Prepares the fake `HOME` and starts the shell inside a pseudo-terminal.
    pub fn spawn(self) -> ShellSession {
        let home = create_fake_home(&self.argv[0]);
        if let Some((name, contents)) = &self.history {
            write_in(&home, name, contents);
        }
        if let Some(config) = &self.config {
            write_in(&home, Path::new(".config/rrsreadline/config.toml"), config);
        }
        for dir in &self.dirs {
            std::fs::create_dir_all(home.join(dir)).expect("create directory in fake HOME");
        }
        for (path, contents) in &self.files {
            write_in(&home, path, contents);
        }

        // Everything the child needs is prepared before `fork`, so the child
        // only performs async-signal-safe calls (`chdir`, `execve`, `_exit`).
        let program = resolve_program(&self.argv[0]);
        let argv: Vec<CString> = self
            .argv
            .iter()
            .map(|arg| CString::new(arg.as_str()).expect("argument without NUL"))
            .collect();
        let envp = self.environment(&home);
        let home_c = CString::new(home.as_os_str().as_bytes()).expect("HOME without NUL");

        let winsize = Winsize {
            ws_row: self.rows,
            ws_col: self.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: the child branch only calls async-signal-safe functions on
        // data allocated before the fork and never returns to Rust code.
        match unsafe { forkpty(Some(&winsize), None) }.expect("forkpty") {
            ForkptyResult::Parent { child, master } => ShellSession {
                master: Some(master),
                child,
                home,
                output: Vec::new(),
                terminal: vt100::Parser::new(
                    std::num::NonZeroU16::new(self.rows).expect("non-zero rows"),
                    std::num::NonZeroU16::new(self.cols).expect("non-zero columns"),
                    0,
                ),
                closed: false,
                query_tail: Vec::new(),
            },
            ForkptyResult::Child => {
                // SAFETY: `home_c` is a valid NUL-terminated path that
                // outlives the call. A failure leaves the inherited directory.
                let _ = unsafe { nix::libc::chdir(home_c.as_ptr()) };
                let _ = execve(program.as_c_str(), &argv, &envp);
                // SAFETY: `_exit` is async-signal-safe and skips destructors
                // and atexit handlers inherited from the test process.
                unsafe { nix::libc::_exit(127) }
            }
        }
    }

    fn environment(&self, home: &Path) -> Vec<CString> {
        let mut env: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(key, _)| !SCRUBBED_ENV.iter().any(|name| OsStr::new(name) == key))
            .collect();
        let mut set = |key: &str, value: OsString| {
            env.retain(|(existing, _)| existing != key);
            env.push((key.into(), value));
        };
        set("HOME", home.as_os_str().to_owned());
        set("TERM", "xterm-256color".into());
        set("LANG", DEFAULT_LOCALE.into());
        for (key, value) in &self.env {
            let value = match value {
                EnvValue::Literal(value) => value.clone(),
                EnvValue::InHome(relative) => home.join(relative).into_os_string(),
            };
            set(key, value);
        }
        env.into_iter()
            .map(|(key, value)| {
                let mut entry = key.into_vec();
                entry.push(b'=');
                entry.extend(value.into_vec());
                CString::new(entry).expect("environment entry without NUL")
            })
            .collect()
    }
}

/// A shell running inside a pseudo-terminal with a disposable `HOME`.
pub struct ShellSession {
    /// Always `Some` until `Drop` closes it.
    master: Option<OwnedFd>,
    child: Pid,
    home: PathBuf,
    output: Vec<u8>,
    /// Terminal emulator fed with every byte since spawn; never cleared.
    terminal: vt100::Parser,
    closed: bool,
    /// The last bytes of the previous read, so a terminal query split
    /// across two reads is still answered.
    query_tail: Vec<u8>,
}

impl ShellSession {
    /// The fake `HOME` directory of the shell.
    pub fn home(&self) -> &Path {
        &self.home
    }

    fn master_fd(&self) -> BorrowedFd<'_> {
        self.master
            .as_ref()
            .expect("pty master is open until drop")
            .as_fd()
    }

    /// Writes raw bytes (keys) to the terminal.
    pub fn send(&self, bytes: &[u8]) {
        let mut remaining = bytes;
        while !remaining.is_empty() {
            let written = write(self.master_fd(), remaining).expect("write to pty master");
            remaining = &remaining[written..];
        }
    }

    /// Everything the shell printed since the last [`clear`](Self::clear),
    /// decoded lossily.
    pub fn output(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    /// Forgets the collected output.
    pub fn clear(&mut self) {
        self.output.clear();
    }

    /// The rendered terminal screen, one string per row with trailing
    /// whitespace removed. Reflects everything printed since spawn,
    /// regardless of [`clear`](Self::clear).
    pub fn screen(&self) -> Vec<String> {
        let (_, cols) = self.terminal.screen().size();
        self.terminal
            .screen()
            .rows(0, cols.get())
            .map(|row| row.trim_end().to_owned())
            .collect()
    }

    /// The rendered screen joined with newlines, for assertion messages.
    pub fn screen_text(&self) -> String {
        self.screen().join("\n")
    }

    /// Cursor position on the rendered screen as `(row, col)`, zero-based.
    pub fn cursor(&self) -> (u16, u16) {
        self.terminal.screen().cursor_position()
    }

    /// Waits until `predicate` accepts the rendered screen rows.
    ///
    /// Panics with `expected {description}` and the rendered screen when the
    /// timeout elapses or the shell exits first.
    pub fn wait_for_screen(
        &mut self,
        description: &str,
        timeout: Duration,
        predicate: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        let deadline = Instant::now() + timeout;
        loop {
            let rows = self.screen();
            if predicate(&rows) {
                return rows;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out after {timeout:?}: expected {description}, screen:\n{}",
                rows.join("\n")
            );
            assert!(
                !self.closed,
                "the shell exited: expected {description}, screen:\n{}",
                rows.join("\n")
            );
            self.read_once(remaining);
        }
    }

    /// Waits until the collected output contains `needle`.
    pub fn wait_for(&mut self, needle: &str, timeout: Duration) -> String {
        self.wait_until(&format!("output containing {needle:?}"), timeout, |text| {
            text.contains(needle)
        })
    }

    /// Waits until `predicate` accepts the collected output and returns it.
    ///
    /// Panics with `expected {description}` and the full output when the
    /// timeout elapses or the shell exits first.
    pub fn wait_until(
        &mut self,
        description: &str,
        timeout: Duration,
        predicate: impl Fn(&str) -> bool,
    ) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let text = self.output();
            if predicate(&text) {
                return text;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out after {timeout:?}: expected {description}, got:\n{text}"
            );
            assert!(
                !self.closed,
                "the shell exited: expected {description}, got:\n{text}"
            );
            self.read_once(remaining);
        }
    }

    /// Reads until the shell has written nothing for `quiet`, then returns
    /// the collected output.
    pub fn drain(&mut self, quiet: Duration) -> String {
        let cap = Instant::now() + MAX_DRAIN;
        while !self.closed && Instant::now() < cap && self.read_once(quiet) {}
        self.output()
    }

    /// [`drain`](Self::drain) with the default [`QUIET_PERIOD`].
    pub fn settle(&mut self) -> String {
        self.drain(QUIET_PERIOD)
    }

    /// Sends keys, waits for the shell to react with any output, and then
    /// for it to become quiet. Use it for steps whose effect is verified
    /// later or only by the absence of some text.
    pub fn send_and_settle(&mut self, bytes: &[u8]) -> String {
        let before = self.output.len();
        self.send(bytes);
        let deadline = Instant::now() + DEFAULT_TIMEOUT;
        while self.output.len() == before && !self.closed {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            self.read_once(remaining);
        }
        self.settle()
    }

    /// Types a setup script and waits until the shell has executed it.
    ///
    /// A ready marker is appended to the script's last line instead of a new
    /// line, so the number of entries in the shell's history is unchanged.
    /// The collected output is cleared afterwards.
    pub fn run_setup(&mut self, script: &str, timeout: Duration) {
        let id = READY_COUNTER.fetch_add(1, Ordering::Relaxed);
        // The echoed command line is `RRS_%s_%s ... READY id`, which does not
        // contain the marker; only the executed `printf` produces it.
        let marker = format!("RRS_READY_{id}");
        let script = script.trim_end_matches('\n');
        self.send(format!("{script}; printf 'RRS_%s_%s\\n' READY {id}\n").as_bytes());
        self.wait_for(&marker, timeout);
        self.settle();
        self.clear();
    }

    /// Polls the terminal once for up to `timeout` and appends what is read.
    /// Returns whether any output arrived.
    fn read_once(&mut self, timeout: Duration) -> bool {
        let mut fds = [PollFd::new(self.master_fd(), PollFlags::POLLIN)];
        let timeout = PollTimeout::try_from(timeout).unwrap_or(PollTimeout::MAX);
        match poll(&mut fds, timeout) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(nix::errno::Errno::EINTR) => return false,
            Err(error) => panic!("poll pty master: {error}"),
        }
        let mut buffer = [0u8; 16_384];
        match read(self.master_fd(), &mut buffer) {
            Ok(0) | Err(_) => {
                // EOF, or EIO on Linux once the child closed the terminal.
                self.closed = true;
                false
            }
            Ok(size) => {
                self.output.extend_from_slice(&buffer[..size]);
                self.terminal.process(&buffer[..size]);
                self.answer_terminal_queries(&buffer[..size]);
                true
            }
        }
    }
}

/// Queries a real terminal answers, as `(request, reply kind)`.
const TERMINAL_QUERIES: &[(&[u8], TerminalQuery)] = &[
    (b"\x1b[c", TerminalQuery::DeviceAttributes),
    (b"\x1b[0c", TerminalQuery::DeviceAttributes),
    (b"\x1b[6n", TerminalQuery::CursorPosition),
];

#[derive(Clone, Copy)]
enum TerminalQuery {
    DeviceAttributes,
    CursorPosition,
}

impl ShellSession {
    /// Answers the primary device attributes (DA1) and cursor position (CPR)
    /// queries found in `chunk`, like a real terminal. Fish 4 sends them at
    /// startup and waits for the DA1 reply before showing its first prompt.
    /// Other queries are left unanswered, as by a terminal that does not
    /// support them.
    fn answer_terminal_queries(&mut self, chunk: &[u8]) {
        let mut scan = std::mem::take(&mut self.query_tail);
        let tail_len = scan.len();
        scan.extend_from_slice(chunk);
        let mut replies = Vec::new();
        for start in 0..scan.len() {
            for (request, kind) in TERMINAL_QUERIES {
                // Queries that ended inside the tail were answered already.
                if scan[start..].starts_with(request) && start + request.len() > tail_len {
                    match kind {
                        TerminalQuery::DeviceAttributes => {
                            replies.extend_from_slice(b"\x1b[?62;22c");
                        }
                        TerminalQuery::CursorPosition => {
                            let (row, col) = self.cursor();
                            replies.extend_from_slice(
                                format!("\x1b[{};{}R", row + 1, col + 1).as_bytes(),
                            );
                        }
                    }
                }
            }
        }
        let keep = scan.len().min(3);
        self.query_tail = scan[scan.len() - keep..].to_vec();
        if !replies.is_empty() && !self.closed {
            self.send(&replies);
        }
    }
}

impl Drop for ShellSession {
    fn drop(&mut self) {
        let _ = kill(self.child, Signal::SIGKILL);
        // Close the master before reaping: on macOS a killed process can
        // block in exit while it waits for unread terminal output to drain.
        drop(self.master.take());
        let _ = waitpid(self.child, None);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Quotes a value for POSIX shells.
pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn create_fake_home(program: &str) -> PathBuf {
    let name = Path::new(program)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("shell");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let sequence = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "rrsreadline-{name}-pty-{}-{sequence}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&home).expect("create fake HOME");
    home
}

fn write_in(home: &Path, relative: &Path, contents: &str) {
    let path = home.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent directory in fake HOME");
    }
    std::fs::write(&path, contents)
        .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

/// Resolves a program name through `PATH`, like `execvp` would.
fn resolve_program(program: &str) -> CString {
    let path = if program.contains('/') {
        PathBuf::from(program)
    } else {
        let search = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&search)
            .map(|dir| dir.join(program))
            .find(|candidate| is_executable(candidate))
            .unwrap_or_else(|| panic!("{program} was not found on PATH"))
    };
    CString::new(path.into_os_string().into_vec()).expect("program path without NUL")
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}
