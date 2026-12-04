use rrsreadline::config::{self, ConfigStatus, Environment, HistorySource, LoadedConfig, Shell};
use rrsreadline::display;
use rrsreadline::history;
use rrsreadline::matching::Matcher;
use rrsreadline::shell::bash;
use rrsreadline::shell::zsh;
use std::io::{self, Write};
use std::process;

const USAGE: &str = "\
Usage:
  rrsreadline init <zsh|bash>
  rrsreadline suggest [--shell zsh|bash|fish] [--history-file PATH] [--null] [--display-width N] [--] <query...>
  rrsreadline doctor [--shell zsh|bash|fish] [--history-file PATH]
  rrsreadline --version | --help";

/// Separates the command from its display rendering with `--display-width`.
const UNIT_SEPARATOR: char = '\x1f';

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Version,
    Help,
    Init(Shell),
    Suggest { options: Options, query: String },
    Doctor(Options),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    shell: Option<Shell>,
    /// `--history-file`; an empty value is treated as "not provided".
    history_file: Option<String>,
    /// `--null`: NUL-terminated records, multi-line entries included.
    null: bool,
    /// `--display-width N`: append a rendering limited to N columns.
    display_width: Option<usize>,
}

fn main() {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let code = match parse_command(&args) {
        Ok(command) => run(command),
        Err(message) => {
            eprintln!("rrsreadline: {message}");
            eprintln!("{USAGE}");
            2
        }
    };
    process::exit(code);
}

fn parse_command(args: &[String]) -> Result<Command, String> {
    let Some((command, rest)) = args.split_first() else {
        return Err("missing command".to_owned());
    };
    match command.as_str() {
        "--version" | "-V" => Ok(Command::Version),
        "--help" | "-h" => Ok(Command::Help),
        "init" => match rest {
            [shell] => match parse_shell(shell)? {
                Shell::Fish => {
                    Err("`init` does not support fish yet (expected zsh or bash)".to_owned())
                }
                shell => Ok(Command::Init(shell)),
            },
            _ => Err("`init` expects exactly one shell: zsh or bash".to_owned()),
        },
        "suggest" => {
            let (options, query) = parse_options(rest)?;
            Ok(Command::Suggest {
                options,
                query: query.join(" "),
            })
        }
        "doctor" => match parse_options(rest)? {
            (options, _) if options.null => Err("`--null` is only valid for suggest".to_owned()),
            (options, _) if options.display_width.is_some() => {
                Err("`--display-width` is only valid for suggest".to_owned())
            }
            (options, []) => Ok(Command::Doctor(options)),
            (_, [unexpected, ..]) => Err(format!("unexpected argument `{unexpected}`")),
        },
        other => Err(format!("unknown command `{other}`")),
    }
}

/// Parses leading flags in any order. Parsing stops at `--` or at the first
/// argument that is not a recognized flag; the remaining arguments are
/// returned untouched.
fn parse_options(args: &[String]) -> Result<(Options, &[String]), String> {
    let mut options = Options::default();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (arg.as_str(), None),
        };
        if arg == "--" {
            index += 1;
            break;
        }
        if flag == "--null" {
            if inline_value.is_some() {
                return Err("`--null` does not take a value".to_owned());
            }
            options.null = true;
            index += 1;
            continue;
        }
        if !matches!(flag, "--shell" | "--history-file" | "--display-width") {
            break;
        }
        let value = match inline_value {
            Some(value) => value,
            None => {
                index += 1;
                args.get(index)
                    .ok_or_else(|| format!("`{flag}` requires a value"))?
            }
        };
        match flag {
            "--shell" => options.shell = Some(parse_shell(value)?),
            "--history-file" => {
                options.history_file = Some(value.to_owned()).filter(|path| !path.is_empty());
            }
            _ => options.display_width = Some(parse_display_width(value)?),
        }
        index += 1;
    }
    Ok((options, &args[index..]))
}

fn parse_shell(value: &str) -> Result<Shell, String> {
    Shell::parse(value)
        .ok_or_else(|| format!("unsupported shell `{value}` (expected zsh, bash or fish)"))
}

fn parse_display_width(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|&width| width >= 1 && value.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or_else(|| {
            format!("`--display-width` expects an integer of at least 1, found `{value}`")
        })
}

fn run(command: Command) -> i32 {
    match command {
        Command::Version => print_text(&format!("rrsreadline {}\n", env!("CARGO_PKG_VERSION"))),
        Command::Help => print_text(&help_text()),
        Command::Init(Shell::Zsh) => print_text(&zsh::generate()),
        Command::Init(Shell::Bash) => {
            let loaded = config::load(&Environment::from_process());
            print_text(&bash::generate(&loaded.config))
        }
        Command::Init(Shell::Fish) => unreachable!("rejected while parsing"),
        Command::Suggest { options, query } => match suggest(&options, &query) {
            Ok(()) => 0,
            Err(message) => {
                eprintln!("rrsreadline: {message}");
                1
            }
        },
        Command::Doctor(options) => doctor(&options),
    }
}

/// Prints matching history entries, newest first (best first in fuzzy
/// mode). See `print_help` and docs/ARCHITECTURE.md for the record format. A
/// missing history file is not an error: this runs on every keystroke, so it
/// prints nothing and succeeds.
fn suggest(options: &Options, query: &str) -> Result<(), String> {
    if query.is_empty() {
        return Ok(());
    }
    let environment = Environment::from_process();
    let loaded = config::load(&environment);
    let shell = options.shell.unwrap_or(Shell::Zsh);
    let location = config::resolve_history(
        &loaded.config,
        options.history_file.as_deref(),
        shell,
        &environment,
    );
    let Some(path) = location.path() else {
        return Err(format!(
            "cannot expand history file `{}`: HOME is not set",
            location.configured
        ));
    };
    let config = loaded.config;
    let matcher = Matcher::new(
        config.matching,
        config.case_sensitive,
        config.max_suggestions,
    );
    let mut collector = matcher.collector(query).with_filter(if options.null {
        null_record_safe
    } else {
        line_record_safe
    });
    let scanned = history::scan_file_newest_first(path, shell.history_format(), |entry| {
        collector.push(entry)
    });
    match scanned {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "cannot read history file {}: {error}",
                path.display()
            ));
        }
    }

    let utf8 =
        options.display_width.is_some() && locale_status(|name| std::env::var(name).ok()).utf8;
    let terminator = if options.null { b'\0' } else { b'\n' };
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut record = String::new();
    let written = collector
        .finish()
        .iter()
        .try_for_each(|suggestion| {
            record.clear();
            record.push_str(&suggestion.text);
            if let Some(width) = options.display_width {
                record.push(UNIT_SEPARATOR);
                record.push_str(&display::render(&suggestion.text, width, utf8));
            }
            output.write_all(record.as_bytes())?;
            output.write_all(&[terminator])
        })
        .and_then(|()| output.flush());
    match written {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("cannot write suggestions: {error}"))
        }
        _ => Ok(()),
    }
}

/// Entries printable in the line protocol: no newline (multi-line commands),
/// no NUL and no unit separator.
fn line_record_safe(entry: &str) -> bool {
    !entry
        .bytes()
        .any(|byte| matches!(byte, b'\n' | b'\0' | 0x1f))
}

/// Entries printable with `--null`: multi-line commands are allowed, NUL and
/// the unit separator are not.
fn null_record_safe(entry: &str) -> bool {
    !entry.bytes().any(|byte| matches!(byte, b'\0' | 0x1f))
}

/// Writes `text` to stdout. A closed pipe (for example `rrsreadline doctor |
/// head -1`) is not an error: the reader has everything it wanted.
fn write_stdout(text: &str) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("cannot write to stdout: {error}"))
        }
        _ => Ok(()),
    }
}

/// Prints `text` and returns the exit status.
fn print_text(text: &str) -> i32 {
    match write_stdout(text) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("rrsreadline: {message}");
            1
        }
    }
}

/// Collects diagnostic output and counts errors.
#[derive(Default)]
struct Report {
    errors: usize,
    /// The report, printed at once when it is complete.
    text: String,
}

impl Report {
    fn line(&mut self, arguments: std::fmt::Arguments<'_>) {
        self.text.push_str(&arguments.to_string());
        self.text.push('\n');
    }

    fn error(&mut self, message: impl AsRef<str>) {
        self.errors += 1;
        self.line(format_args!("  error: {}", message.as_ref()));
    }

    fn warning(&mut self, message: impl AsRef<str>) {
        self.line(format_args!("  warning: {}", message.as_ref()));
    }
}

/// Appends a line to a [`Report`], like `println!`.
macro_rules! outln {
    ($report:expr, $($argument:tt)*) => {
        $report.line(format_args!($($argument)*))
    };
}

fn doctor(options: &Options) -> i32 {
    let mut report = Report::default();
    let environment = Environment::from_process();
    outln!(report, "rrsreadline {}", env!("CARGO_PKG_VERSION"));

    let (shell, shell_source) = match options.shell {
        Some(shell) => (shell, "--shell"),
        None => match login_shell() {
            Some(shell) => (shell, "$SHELL"),
            None => (Shell::Zsh, "default"),
        },
    };
    outln!(report, "shell: {shell} (from {shell_source})");

    let loaded = config::load(&environment);
    doctor_config(&loaded, &mut report);

    let config = &loaded.config;
    outln!(report, "settings:");
    outln!(report, "  matching = {}", config.matching.name());
    outln!(report, "  max_suggestions = {}", config.max_suggestions);
    outln!(report, "  case_sensitive = {}", config.case_sensitive);
    match &config.history_file {
        Some(path) => outln!(report, "  history_file = {path:?}"),
        None => outln!(report, "  history_file = (not set)"),
    }

    let location =
        config::resolve_history(config, options.history_file.as_deref(), shell, &environment);
    match location.path() {
        None => {
            outln!(
                report,
                "history file: {} ({})",
                location.configured,
                location.source.describe()
            );
            report.error("cannot expand `~`: HOME is not set");
        }
        Some(path) => {
            outln!(
                report,
                "history file: {} ({})",
                path.display(),
                location.source.describe()
            );
            match history::load_file(path, shell.history_format()) {
                Ok(history) => {
                    let multiline = history
                        .entries()
                        .iter()
                        .filter(|entry| entry.contains('\n'))
                        .count();
                    outln!(
                        report,
                        "  readable: yes, {} entries",
                        history.entries().len()
                    );
                    if multiline > 0 {
                        outln!(
                            report,
                            "  note: {multiline} multi-line entries (only listed by `suggest --null`)"
                        );
                    }
                    if history.invalid_entries() > 0 {
                        report.warning(format!(
                            "{} entries skipped: not valid UTF-8",
                            history.invalid_entries()
                        ));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    report.error("not found");
                }
                Err(error) => report.error(format!("cannot read: {error}")),
            }
        }
    }
    if location.source == HistorySource::Default && shell != Shell::Fish {
        outln!(
            report,
            "  note: the shell integration passes $HISTFILE; run `rrsreadline doctor --shell {shell} --history-file \"$HISTFILE\"` to check that file"
        );
    }

    let locale = locale_status(|name| std::env::var(name).ok());
    outln!(report, "locale: {}", locale.description);
    if !locale.utf8 {
        report.warning(
            "the locale does not look UTF-8; non-ASCII commands may be displayed incorrectly",
        );
    }

    let status = if report.errors == 0 {
        outln!(report, "status: ok");
        0
    } else {
        let errors = report.errors;
        outln!(report, "status: {errors} error(s)");
        1
    };
    match write_stdout(&report.text) {
        Ok(()) => status,
        Err(message) => {
            eprintln!("rrsreadline: {message}");
            1
        }
    }
}

fn doctor_config(loaded: &LoadedConfig, report: &mut Report) {
    match &loaded.path {
        None => outln!(report, "config file: (unknown: HOME is not set)"),
        Some(path) => outln!(report, "config file: {}", path.display()),
    }
    match &loaded.status {
        ConfigStatus::NoPath => outln!(report, "  using defaults"),
        ConfigStatus::Missing => outln!(report, "  not found; using defaults"),
        ConfigStatus::Loaded => outln!(report, "  loaded"),
        ConfigStatus::Unreadable(error) => {
            report.error(format!("cannot read: {error}; using defaults"));
        }
        ConfigStatus::Invalid => {
            report.error("could not be parsed (details below); using defaults")
        }
    }
    for warning in &loaded.warnings {
        report.warning(warning);
    }
}

fn login_shell() -> Option<Shell> {
    let value = std::env::var("SHELL").ok()?;
    Shell::parse(value.rsplit('/').next()?)
}

#[derive(Debug, PartialEq, Eq)]
struct LocaleStatus {
    description: String,
    utf8: bool,
}

/// Determines the effective character-type locale following POSIX
/// precedence: `LC_ALL`, then `LC_CTYPE`, then `LANG`. Empty values are
/// ignored.
fn locale_status(lookup: impl Fn(&str) -> Option<String>) -> LocaleStatus {
    for name in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Some(value) = lookup(name).filter(|value| !value.is_empty()) {
            let lowercase = value.to_ascii_lowercase();
            let utf8 = lowercase.contains("utf-8") || lowercase.contains("utf8");
            return LocaleStatus {
                description: format!(
                    "{name}={value} ({})",
                    if utf8 { "UTF-8" } else { "not UTF-8" }
                ),
                utf8,
            };
        }
    }
    LocaleStatus {
        description: "LC_ALL, LC_CTYPE and LANG are unset (C locale, not UTF-8)".to_owned(),
        utf8: false,
    }
}

fn help_text() -> String {
    format!(
        "rrsreadline {version}
Shell history suggestions for Zsh, Bash and Fish history files.

{USAGE}

Commands:
  init      Print the integration script; evaluate it from the shell startup file.
  suggest   Print matching history entries: newest first (prefix/contains), or
            best match first (fuzzy). Used by the shell integration on every
            keystroke. An empty query or a missing history file prints nothing.
  doctor    Check the configuration, history file and locale.

Options:
  --shell zsh|bash|fish History format and default history file (suggest
                        defaults to zsh; doctor defaults to $SHELL, then zsh).
                        Fish defaults to $XDG_DATA_HOME/fish/fish_history, else
                        ~/.local/share/fish/fish_history.
  --history-file PATH   History file to read, normally the shell's $HISTFILE.
                        An empty value is ignored. `history_file` in the
                        configuration file takes precedence.
  --null                (suggest) End each record with a NUL byte instead of a
                        newline and include multi-line entries (with real
                        newlines).
  --display-width N     (suggest) N >= 1. Each record becomes COMMAND, a 0x1F
                        (unit separator) byte, then DISPLAY: the command on
                        one terminal-safe line of at most N columns. Newline
                        -> ` ↵ `, tab -> one space, other control characters
                        (C0, DEL, C1) -> `?`; if longer than N columns it is
                        cut and ends with `…`. When the locale (LC_ALL,
                        LC_CTYPE, LANG) is not UTF-8: ` \\n ` and `...`.
  --                    End of options; the remaining arguments form the query.

suggest output: one record per suggestion, terminated by a newline (or NUL with
--null). COMMAND is the history entry unchanged. Without --null, multi-line
entries are skipped; entries containing NUL or 0x1F are always skipped.

Configuration file: $XDG_CONFIG_HOME/rrsreadline/config.toml if it exists,
otherwise ~/.config/rrsreadline/config.toml.
",
        version = env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn suggest(shell: Option<Shell>, history_file: Option<&str>, query: &str) -> Command {
        Command::Suggest {
            options: Options {
                shell,
                history_file: history_file.map(str::to_owned),
                ..Options::default()
            },
            query: query.to_owned(),
        }
    }

    fn suggest_v2(null: bool, display_width: Option<usize>, query: &str) -> Command {
        Command::Suggest {
            options: Options {
                shell: Some(Shell::Zsh),
                history_file: Some("/h".to_owned()),
                null,
                display_width,
            },
            query: query.to_owned(),
        }
    }

    #[test]
    fn parses_protocol_v2_flags() {
        let base = ["suggest", "--shell", "zsh", "--history-file", "/h"];
        let parse = |extra: &[&str]| {
            let mut all = base.to_vec();
            all.extend_from_slice(extra);
            parse_command(&args(&all))
        };
        assert_eq!(
            parse(&["--null", "--", "git"]),
            Ok(suggest_v2(true, None, "git"))
        );
        assert_eq!(
            parse(&["--display-width", "40", "--", "git"]),
            Ok(suggest_v2(false, Some(40), "git"))
        );
        assert_eq!(
            parse(&["--display-width=1", "--null", "--", "git", "st"]),
            Ok(suggest_v2(true, Some(1), "git st"))
        );
        assert_eq!(
            parse(&["--", "--null", "x"]),
            Ok(suggest_v2(false, None, "--null x"))
        );
        // Flags in any order, before the query.
        assert_eq!(
            parse_command(&args(&[
                "suggest",
                "--null",
                "--history-file",
                "/h",
                "--display-width",
                "7",
                "--shell",
                "zsh",
                "git"
            ])),
            Ok(suggest_v2(true, Some(7), "git"))
        );
    }

    #[test]
    fn rejects_invalid_protocol_v2_flags() {
        for width in ["0", "-1", "x", "", "1.5", "+3", " 3"] {
            let error =
                parse_command(&args(&["suggest", "--display-width", width, "git"])).unwrap_err();
            assert!(error.contains("--display-width"), "{width:?}: {error}");
        }
        assert!(
            parse_command(&args(&["suggest", "--display-width"]))
                .unwrap_err()
                .contains("requires a value")
        );
        assert!(
            parse_command(&args(&["suggest", "--null=1", "git"]))
                .unwrap_err()
                .contains("does not take a value")
        );
        assert!(parse_command(&args(&["doctor", "--null"])).is_err());
        assert!(parse_command(&args(&["doctor", "--display-width", "3"])).is_err());
    }

    #[test]
    fn parses_legacy_suggest_forms() {
        assert_eq!(
            parse_command(&args(&["suggest", "git", "st"])),
            Ok(suggest(None, None, "git st"))
        );
        assert_eq!(
            parse_command(&args(&["suggest", "--shell", "bash", "git"])),
            Ok(suggest(Some(Shell::Bash), None, "git"))
        );
    }

    #[test]
    fn parses_flags_in_any_order() {
        let expected = suggest(Some(Shell::Bash), Some("/h"), "ls -la");
        assert_eq!(
            parse_command(&args(&[
                "suggest",
                "--history-file",
                "/h",
                "--shell",
                "bash",
                "--",
                "ls",
                "-la"
            ])),
            Ok(expected)
        );
        assert_eq!(
            parse_command(&args(&[
                "suggest",
                "--shell=bash",
                "--history-file=/h",
                "ls",
                "-la"
            ])),
            Ok(suggest(Some(Shell::Bash), Some("/h"), "ls -la"))
        );
    }

    #[test]
    fn double_dash_ends_flags() {
        assert_eq!(
            parse_command(&args(&["suggest", "--", "--shell", "x"])),
            Ok(suggest(None, None, "--shell x"))
        );
        assert_eq!(
            parse_command(&args(&["suggest", "--shell", "zsh", "--"])),
            Ok(suggest(Some(Shell::Zsh), None, ""))
        );
    }

    #[test]
    fn query_starts_at_first_non_flag() {
        assert_eq!(
            parse_command(&args(&["suggest", "git", "--shell", "bash"])),
            Ok(suggest(None, None, "git --shell bash"))
        );
        assert_eq!(
            parse_command(&args(&["suggest", "--unknown", "x"])),
            Ok(suggest(None, None, "--unknown x"))
        );
    }

    #[test]
    fn empty_history_file_means_not_provided() {
        assert_eq!(
            parse_command(&args(&["suggest", "--history-file", "", "--", "git"])),
            Ok(suggest(None, None, "git"))
        );
    }

    #[test]
    fn rejects_unknown_shells_and_missing_values() {
        assert!(
            parse_command(&args(&["suggest", "--shell", "tcsh", "git"]))
                .unwrap_err()
                .contains("unsupported shell `tcsh`")
        );
        assert_eq!(
            parse_command(&args(&["suggest", "--shell", "fish", "git"])),
            Ok(suggest(Some(Shell::Fish), None, "git"))
        );
        assert!(
            parse_command(&args(&["suggest", "--shell"]))
                .unwrap_err()
                .contains("requires a value")
        );
        assert!(parse_command(&args(&["init", "fish"])).is_err());
        assert!(parse_command(&args(&["init"])).is_err());
        assert!(parse_command(&args(&[])).is_err());
        assert!(parse_command(&args(&["frobnicate"])).is_err());
    }

    #[test]
    fn parses_doctor_and_rejects_positional_arguments() {
        assert_eq!(
            parse_command(&args(&[
                "doctor",
                "--shell",
                "bash",
                "--history-file",
                "~/h"
            ])),
            Ok(Command::Doctor(Options {
                shell: Some(Shell::Bash),
                history_file: Some("~/h".to_owned()),
                ..Options::default()
            }))
        );
        assert_eq!(
            parse_command(&args(&["doctor"])),
            Ok(Command::Doctor(Options::default()))
        );
        assert!(parse_command(&args(&["doctor", "extra"])).is_err());
    }

    #[test]
    fn parses_init_version_and_help() {
        assert_eq!(
            parse_command(&args(&["init", "zsh"])),
            Ok(Command::Init(Shell::Zsh))
        );
        assert_eq!(
            parse_command(&args(&["init", "bash"])),
            Ok(Command::Init(Shell::Bash))
        );
        assert_eq!(parse_command(&args(&["-V"])), Ok(Command::Version));
        assert_eq!(parse_command(&args(&["--help"])), Ok(Command::Help));
    }

    #[test]
    fn locale_follows_posix_precedence() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        };
        assert!(locale_status(env(&[("LANG", "en_US.UTF-8")])).utf8);
        assert!(locale_status(env(&[("LANG", "C.utf8")])).utf8);
        assert!(!locale_status(env(&[("LC_ALL", "C"), ("LANG", "en_US.UTF-8")])).utf8);
        assert!(locale_status(env(&[("LC_ALL", ""), ("LC_CTYPE", "UTF-8"), ("LANG", "C")])).utf8);
        let unset = locale_status(env(&[]));
        assert!(!unset.utf8);
        assert!(unset.description.contains("unset"));
    }
}
