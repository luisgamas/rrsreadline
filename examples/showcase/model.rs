//! Types used to describe showcase scenarios and the screens they capture.
//!
//! Scenarios are declared in `scenarios.rs` with the builders below; the
//! engine (`engine.rs`) runs them and the report (`report.rs`) renders them.
//! Some keys and builders are not used by the current scenarios; they are
//! here for the next ones.

#![allow(dead_code)]

use std::time::Duration;

/// Keys that scenarios send to the terminal.
pub mod keys {
    pub const UP: &[u8] = b"\x1b[A";
    pub const DOWN: &[u8] = b"\x1b[B";
    /// Arrows in application cursor mode (`echoti smkx`, used by oh-my-zsh).
    pub const APP_UP: &[u8] = b"\x1bOA";
    pub const APP_DOWN: &[u8] = b"\x1bOB";
    pub const ENTER: &[u8] = b"\r";
    pub const TAB: &[u8] = b"\t";
    pub const ESCAPE: &[u8] = b"\x1b";
    pub const BACKSPACE: &[u8] = b"\x7f";
    pub const CTRL_C: &[u8] = b"\x03";
    pub const CTRL_G: &[u8] = b"\x07";
    pub const F2: &[u8] = b"\x1b[12~";
}

/// Where a scenario runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `zsh -f` in a pseudo-terminal, with the integration evaluated.
    Zsh,
    /// `bash --norc --noprofile -i` (4.4 or newer) in a pseudo-terminal.
    Bash,
    /// The binary run directly; each step is one command line.
    Cli,
}

impl Shell {
    /// The prompt every session uses, so checks can find the prompt row.
    pub fn prompt(self) -> &'static str {
        match self {
            Shell::Zsh => "demo% ",
            Shell::Bash => "demo$ ",
            Shell::Cli => "$ ",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Shell::Zsh => "Zsh",
            Shell::Bash => "Bash",
            Shell::Cli => "CLI",
        }
    }

    /// The history file the scenario's fixture is written to, inside the
    /// session's temporary `HOME`.
    pub fn history_file(self) -> &'static str {
        match self {
            Shell::Bash => ".bash_history",
            Shell::Zsh | Shell::Cli => ".zsh_history",
        }
    }
}

pub type Predicate = Box<dyn Fn(&Screen) -> bool>;

/// What a step does.
pub enum Action {
    /// Bytes written to the terminal (Zsh/Bash scenarios).
    Keys(Vec<u8>),
    /// Arguments passed to the binary (CLI scenarios).
    Run(Vec<String>),
}

/// When a step is considered finished, before its screen is captured.
pub enum Ready {
    /// Wait for some output, then for the terminal to stay quiet.
    Settle,
    /// Wait until the screen matches (or the timeout elapses), then settle.
    Screen(String, Predicate),
    /// Wait a fixed time (for example the Escape key timeout), then settle.
    Pause(Duration),
}

/// The improvement a step demonstrates: the "after" binary must satisfy it
/// and the "before" binary is expected not to.
pub struct Check {
    pub description: String,
    pub predicate: Predicate,
}

pub struct Step {
    pub caption: String,
    pub action: Action,
    pub ready: Ready,
    pub timeout: Duration,
    pub expect: Option<Check>,
}

/// Default time a step may take before it is marked as timed out.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(6);

impl Step {
    /// Sends `keys` to the shell.
    pub fn keys(caption: &str, keys: impl AsRef<[u8]>) -> Self {
        Self {
            caption: caption.to_owned(),
            action: Action::Keys(keys.as_ref().to_vec()),
            ready: Ready::Settle,
            timeout: STEP_TIMEOUT,
            expect: None,
        }
    }

    /// Runs the binary with `args` (CLI scenarios).
    pub fn run(caption: &str, args: &[&str]) -> Self {
        Self {
            caption: caption.to_owned(),
            action: Action::Run(args.iter().map(|arg| (*arg).to_owned()).collect()),
            ready: Ready::Settle,
            timeout: Duration::from_secs(10),
            expect: None,
        }
    }

    /// Waits until `predicate` holds before capturing the screen.
    pub fn until(
        mut self,
        description: &str,
        predicate: impl Fn(&Screen) -> bool + 'static,
    ) -> Self {
        self.ready = Ready::Screen(description.to_owned(), Box::new(predicate));
        self
    }

    /// Waits `millis` before capturing the screen.
    pub fn pause(mut self, millis: u64) -> Self {
        self.ready = Ready::Pause(Duration::from_millis(millis));
        self
    }

    /// The improvement shown by this step (see [`Check`]).
    pub fn expect(
        mut self,
        description: &str,
        predicate: impl Fn(&Screen) -> bool + 'static,
    ) -> Self {
        self.expect = Some(Check {
            description: description.to_owned(),
            predicate: Box::new(predicate),
        });
        self
    }
}

pub struct Scenario {
    pub id: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
    /// Short descriptions for the summary table.
    pub before_summary: &'static str,
    pub after_summary: &'static str,
    pub shell: Shell,
    pub history: Vec<u8>,
    pub config: Option<&'static str>,
    pub env: Vec<(&'static str, &'static str)>,
    pub rows: u16,
    pub cols: u16,
    /// Shell code run before the integration is evaluated.
    pub prelude: &'static str,
    /// Shell code run after the integration is evaluated.
    pub epilogue: &'static str,
    /// The feature does not exist in the "before" binary.
    pub after_only: bool,
    pub steps: Vec<Step>,
}

impl Scenario {
    pub fn new(shell: Shell, id: &'static str, title: &'static str) -> Self {
        Self {
            id,
            title,
            explanation: "",
            before_summary: "",
            after_summary: "",
            shell,
            history: Vec::new(),
            config: None,
            env: Vec::new(),
            rows: 12,
            cols: 80,
            prelude: "",
            epilogue: "",
            after_only: false,
            steps: Vec::new(),
        }
    }

    pub fn explain(mut self, text: &'static str) -> Self {
        self.explanation = text;
        self
    }

    pub fn summary(mut self, before: &'static str, after: &'static str) -> Self {
        self.before_summary = before;
        self.after_summary = after;
        self
    }

    /// The history file contents (raw bytes, so invalid UTF-8 is possible).
    pub fn history(mut self, contents: impl AsRef<[u8]>) -> Self {
        self.history = contents.as_ref().to_vec();
        self
    }

    /// `~/.config/rrsreadline/config.toml`.
    pub fn config(mut self, contents: &'static str) -> Self {
        self.config = Some(contents);
        self
    }

    pub fn env(mut self, key: &'static str, value: &'static str) -> Self {
        self.env.push((key, value));
        self
    }

    pub fn size(mut self, rows: u16, cols: u16) -> Self {
        self.rows = rows;
        self.cols = cols;
        self
    }

    pub fn prelude(mut self, code: &'static str) -> Self {
        self.prelude = code;
        self
    }

    pub fn epilogue(mut self, code: &'static str) -> Self {
        self.epilogue = code;
        self
    }

    pub fn after_only(mut self) -> Self {
        self.after_only = true;
        self
    }

    pub fn step(mut self, step: Step) -> Self {
        self.steps.push(step);
        self
    }
}

/// A terminal color as reported by `vt100`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

/// One cell of a captured screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    /// The right half of a wide character; it is not rendered.
    pub continuation: bool,
}

/// A captured terminal screen.
#[derive(Clone, Debug)]
pub struct Screen {
    /// Rows with trailing whitespace removed.
    pub rows: Vec<String>,
    pub cells: Vec<Vec<Cell>>,
    /// `(row, col)`, zero-based; `None` when the cursor is hidden.
    pub cursor: Option<(u16, u16)>,
    pub prompt: &'static str,
}

impl Screen {
    pub fn text(&self) -> String {
        self.rows.join("\n")
    }

    pub fn contains(&self, needle: &str) -> bool {
        self.rows.iter().any(|row| row.contains(needle))
    }

    /// Whether a row is exactly `line` (ignoring surrounding spaces).
    pub fn has_line(&self, line: &str) -> bool {
        self.rows.iter().any(|row| row.trim() == line)
    }

    /// The last row showing the prompt followed by exactly `buffer`.
    pub fn prompt_row(&self, buffer: &str) -> Option<usize> {
        let expected = format!("{}{buffer}", self.prompt);
        let expected = expected.trim_end();
        self.rows.iter().rposition(|row| row == expected)
    }

    /// The trimmed rows below `row`, up to the first blank row.
    pub fn below(&self, row: usize) -> Vec<String> {
        self.rows
            .iter()
            .skip(row + 1)
            .map(|line| line.trim().to_owned())
            .take_while(|line| !line.is_empty())
            .collect()
    }

    /// The rows drawn below the prompt with `buffer`.
    pub fn list(&self, buffer: &str) -> Option<Vec<String>> {
        self.prompt_row(buffer).map(|row| self.below(row))
    }

    /// Whether the list below the prompt with `buffer` is exactly `items`.
    pub fn has_list(&self, buffer: &str, items: &[&str]) -> bool {
        self.list(buffer).is_some_and(|list| list == items)
    }

    /// Whether some list is shown below the prompt with `buffer`.
    pub fn shows_list(&self, buffer: &str) -> bool {
        self.list(buffer).is_some_and(|list| !list.is_empty())
    }

    /// Whether the prompt with `buffer` is the last non-blank row.
    pub fn without_list(&self, buffer: &str) -> bool {
        self.prompt_row(buffer)
            .is_some_and(|row| self.last_row() == Some(row))
    }

    /// Index of the last non-blank row.
    pub fn last_row(&self) -> Option<usize> {
        self.rows.iter().rposition(|row| !row.trim().is_empty())
    }

    /// The row after `row`, if any.
    pub fn row_after(&self, row: usize) -> Option<&str> {
        self.rows.get(row + 1).map(String::as_str)
    }

    /// Whether the last non-blank row is an empty prompt.
    pub fn ends_with_empty_prompt(&self) -> bool {
        self.last_row()
            .is_some_and(|row| self.rows[row] == self.prompt.trim_end())
    }
}
