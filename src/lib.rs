//! Portable suggestion engine for rRsReadLine.
//!
//! The core is shell-independent: [`config`] loads user settings and resolves
//! the history file, [`history`] parses Zsh/Bash history files, and
//! [`matching`] turns a query into suggestions. The [`shell`] modules generate
//! the Zsh/Bash integrations, which own navigation and rendering and talk to
//! the binary through the line-based `rrsreadline suggest` protocol.

pub mod config;
pub mod history;
pub mod matching;
pub mod shell;

pub use config::{Config, MatchingMode, Shell};
pub use history::{History, HistoryFormat};
pub use matching::{Matcher, Suggestion};
