//! Portable suggestion engine for rRsReadLine.
//!
//! The core is shell-independent: [`config`] loads user settings and resolves
//! the history file, [`history`] parses Zsh/Bash/Fish history files (forwards,
//! or newest first with early exit), [`matching`] turns a query into
//! suggestions (prefix, substring or fuzzy) and [`display`] renders a command
//! as a single, width-limited, terminal-safe line. The [`shell`] modules
//! generate the shell integrations, which own navigation and rendering and
//! talk to the binary through the `rrsreadline suggest` protocol.

pub mod config;
pub mod display;
pub mod history;
pub mod matching;
pub mod shell;

pub use config::{Config, MatchingMode, Shell};
pub use history::{History, HistoryFormat};
pub use matching::{Matcher, Suggestion};
