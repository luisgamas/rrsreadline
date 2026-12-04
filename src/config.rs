//! User configuration and history file resolution.
//!
//! The configuration file is optional and parsed leniently: a TOML syntax
//! error falls back to the defaults, and an invalid individual value falls
//! back to that value's default while the rest of the file still applies.
//! Every problem is reported as a human-readable warning (shown by
//! `rrsreadline doctor`) instead of failing the keystroke-driven `suggest`.

use crate::history::HistoryFormat;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Shells with an integration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
}

impl Shell {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "zsh" => Some(Self::Zsh),
            "bash" => Some(Self::Bash),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Zsh => "zsh",
            Self::Bash => "bash",
            Self::Fish => "fish",
        }
    }

    pub fn history_format(self) -> HistoryFormat {
        match self {
            Self::Zsh => HistoryFormat::Zsh,
            Self::Bash => HistoryFormat::Bash,
            Self::Fish => HistoryFormat::Fish,
        }
    }

    /// History file used when neither the configuration nor the shell
    /// integration provides one: `~/.zsh_history`, `~/.bash_history`, or
    /// `$XDG_DATA_HOME/fish/fish_history` (falling back to
    /// `~/.local/share/fish/fish_history` when `XDG_DATA_HOME` is unset or
    /// relative).
    pub fn default_history_file(self, environment: &Environment) -> String {
        match self {
            Self::Zsh => "~/.zsh_history".to_owned(),
            Self::Bash => "~/.bash_history".to_owned(),
            Self::Fish => match environment.xdg_data_home() {
                Some(data) => data
                    .join("fish")
                    .join("fish_history")
                    .to_string_lossy()
                    .into_owned(),
                None => "~/.local/share/fish/fish_history".to_owned(),
            },
        }
    }
}

impl fmt::Display for Shell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchingMode {
    #[default]
    Prefix,
    Contains,
    Fuzzy,
}

impl MatchingMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Contains => "contains",
            Self::Fuzzy => "fuzzy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub matching: MatchingMode,
    pub max_suggestions: usize,
    pub case_sensitive: bool,
    /// History file explicitly configured by the user, if any. It takes
    /// precedence over the path passed by the shell integration.
    pub history_file: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            matching: MatchingMode::Prefix,
            max_suggestions: 10,
            case_sensitive: false,
            history_file: None,
        }
    }
}

impl Config {
    /// Parses a configuration file's contents. Never fails: problems are
    /// returned as warnings and the affected values keep their defaults.
    pub fn from_toml_str(contents: &str) -> (Self, Vec<String>) {
        let (config, warnings, _) = Self::parse(contents);
        (config, warnings)
    }

    /// Like [`Config::from_toml_str`], also reporting whether the contents
    /// were syntactically valid TOML.
    fn parse(contents: &str) -> (Self, Vec<String>, bool) {
        let mut config = Self::default();
        let mut warnings = Vec::new();
        let mut table = match toml::from_str::<toml::Table>(contents) {
            Ok(table) => table,
            Err(error) => {
                warnings.push(syntax_error_message(contents, &error));
                return (config, warnings, false);
            }
        };

        if let Some(value) = take(
            &mut table,
            "matching",
            "\"prefix\", \"contains\" or \"fuzzy\"",
            &mut warnings,
        ) {
            config.matching = value;
        }
        if let Some(value) = take(
            &mut table,
            "max_suggestions",
            "a non-negative integer",
            &mut warnings,
        ) {
            config.max_suggestions = value;
        }
        if let Some(value) = take(&mut table, "case_sensitive", "true or false", &mut warnings) {
            config.case_sensitive = value;
        }
        if let Some(value) = take::<String>(&mut table, "history_file", "a string", &mut warnings) {
            if value.is_empty() {
                warnings.push("`history_file` is empty; ignoring it".to_owned());
            } else {
                config.history_file = Some(value);
            }
        }
        for key in table.keys() {
            warnings.push(format!("unknown key `{key}` ignored"));
        }
        (config, warnings, true)
    }
}

/// Removes `key` from `table` and deserializes it, recording a warning and
/// returning `None` when the value has the wrong type or is out of range.
fn take<T: DeserializeOwned>(
    table: &mut toml::Table,
    key: &str,
    expected: &str,
    warnings: &mut Vec<String>,
) -> Option<T> {
    let value = table.remove(key)?;
    let shown = value.to_string();
    match value.try_into() {
        Ok(parsed) => Some(parsed),
        Err(_) => {
            warnings.push(format!(
                "invalid value for `{key}`: expected {expected}, found {shown}; using the default"
            ));
            None
        }
    }
}

fn syntax_error_message(contents: &str, error: &toml::de::Error) -> String {
    let location = error.span().and_then(|span| {
        let before = contents.get(..span.start)?;
        let line = before.matches('\n').count() + 1;
        let column = before.chars().rev().take_while(|&c| c != '\n').count() + 1;
        Some(format!(" at line {line}, column {column}"))
    });
    format!(
        "TOML syntax error{}: {}; using the default configuration",
        location.unwrap_or_default(),
        error.message().trim()
    )
}

/// Environment values that influence configuration and path resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
}

impl Environment {
    pub fn from_process() -> Self {
        let path = |name| {
            env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            home: path("HOME"),
            xdg_config_home: path("XDG_CONFIG_HOME"),
            xdg_data_home: path("XDG_DATA_HOME"),
        }
    }

    /// `XDG_DATA_HOME`, unless it is relative (ignored, as required by the
    /// XDG Base Directory specification).
    pub fn xdg_data_home(&self) -> Option<&Path> {
        self.xdg_data_home
            .as_deref()
            .filter(|data| data.is_absolute())
    }

    /// Candidate configuration files, in order of preference:
    /// `$XDG_CONFIG_HOME/rrsreadline/config.toml`, then
    /// `~/.config/rrsreadline/config.toml`. Relative `XDG_CONFIG_HOME` values
    /// are ignored, as required by the XDG Base Directory specification.
    pub fn config_candidates(&self) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(xdg) = self
            .xdg_config_home
            .as_ref()
            .filter(|xdg| xdg.is_absolute())
        {
            candidates.push(xdg.join("rrsreadline").join("config.toml"));
        }
        if let Some(home) = &self.home {
            let path = home.join(".config").join("rrsreadline").join("config.toml");
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
        candidates
    }

    /// The configuration file to use: the first candidate that exists, or the
    /// preferred one when none exists.
    pub fn config_path(&self) -> Option<PathBuf> {
        let candidates = self.config_candidates();
        candidates
            .iter()
            .find(|path| path.exists())
            .or_else(|| candidates.first())
            .cloned()
    }

    /// Expands a leading `~` or `~/`. Returns `None` when the value needs a
    /// home directory that is not known.
    pub fn expand_tilde(&self, value: &str) -> Option<PathBuf> {
        if value == "~" {
            return self.home.clone();
        }
        if let Some(rest) = value.strip_prefix("~/") {
            return self.home.as_ref().map(|home| home.join(rest));
        }
        Some(PathBuf::from(value))
    }
}

/// State of the configuration file after loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigStatus {
    /// No configuration path could be determined (no `HOME`).
    NoPath,
    /// The file does not exist; defaults are used.
    Missing,
    /// The file was read and parsed (possibly with warnings).
    Loaded,
    /// The file exists but could not be read; defaults are used.
    Unreadable(String),
    /// The file is not valid TOML; defaults are used.
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfig {
    pub config: Config,
    pub path: Option<PathBuf>,
    pub status: ConfigStatus,
    pub warnings: Vec<String>,
}

/// Loads the configuration file for `environment`.
pub fn load(environment: &Environment) -> LoadedConfig {
    load_from(environment.config_path())
}

/// Loads the configuration from `path` (if any).
pub fn load_from(path: Option<PathBuf>) -> LoadedConfig {
    let mut loaded = LoadedConfig {
        config: Config::default(),
        path,
        status: ConfigStatus::NoPath,
        warnings: Vec::new(),
    };
    let Some(path) = &loaded.path else {
        return loaded;
    };
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            loaded.status = ConfigStatus::Missing;
        }
        Err(error) => {
            loaded.status = ConfigStatus::Unreadable(error.to_string());
        }
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => {
                loaded.status = ConfigStatus::Invalid;
                loaded.warnings.push(
                    "configuration file is not valid UTF-8; using the default configuration"
                        .to_owned(),
                );
            }
            Ok(contents) => {
                let (config, warnings, valid) = Config::parse(&contents);
                loaded.status = if valid {
                    ConfigStatus::Loaded
                } else {
                    ConfigStatus::Invalid
                };
                loaded.config = config;
                loaded.warnings = warnings;
            }
        },
    }
    loaded
}

/// Where the effective history file path came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistorySource {
    /// `history_file` in the configuration file.
    Config,
    /// `--history-file`, normally the shell's `$HISTFILE`.
    CommandLine,
    /// The per-shell default.
    Default,
}

impl HistorySource {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Config => "history_file in the configuration",
            Self::CommandLine => "--history-file (the shell's $HISTFILE)",
            Self::Default => "per-shell default",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryLocation {
    /// The path before `~` expansion.
    pub configured: String,
    pub source: HistorySource,
    expanded: Option<PathBuf>,
}

impl HistoryLocation {
    /// The expanded path, or `None` when `~` could not be expanded because
    /// `HOME` is not set.
    pub fn path(&self) -> Option<&Path> {
        self.expanded.as_deref()
    }
}

/// Resolves the history file: an explicit `history_file` in the configuration
/// wins over `--history-file` (passed by the integration from `$HISTFILE`),
/// which wins over the shell's default. An empty `--history-file` value means
/// "not provided".
pub fn resolve_history(
    config: &Config,
    command_line: Option<&str>,
    shell: Shell,
    environment: &Environment,
) -> HistoryLocation {
    let (configured, source) = if let Some(path) = &config.history_file {
        (path.clone(), HistorySource::Config)
    } else if let Some(path) = command_line.filter(|path| !path.is_empty()) {
        (path.to_owned(), HistorySource::CommandLine)
    } else {
        (
            shell.default_history_file(environment),
            HistorySource::Default,
        )
    };
    HistoryLocation {
        expanded: environment.expand_tilde(&configured),
        configured,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> Environment {
        Environment {
            home: Some(PathBuf::from("/home/me")),
            xdg_config_home: None,
            xdg_data_home: None,
        }
    }

    #[test]
    fn defaults_are_sensible() {
        let config = Config::default();
        assert_eq!(config.matching, MatchingMode::Prefix);
        assert_eq!(config.max_suggestions, 10);
        assert!(!config.case_sensitive);
        assert_eq!(config.history_file, None);
    }

    #[test]
    fn parses_a_valid_file_without_warnings() {
        let (config, warnings) = Config::from_toml_str(
            "matching = \"contains\"\nmax_suggestions = 3\ncase_sensitive = true\nhistory_file = \"~/h\"\n",
        );
        assert_eq!(
            config,
            Config {
                matching: MatchingMode::Contains,
                max_suggestions: 3,
                case_sensitive: true,
                history_file: Some("~/h".to_owned()),
            }
        );
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn invalid_values_fall_back_individually() {
        let (config, warnings) = Config::from_toml_str(
            "matching = \"regex\"\nmax_suggestions = -1\ncase_sensitive = \"yes\"\nhistory_file = 3\n",
        );
        assert_eq!(config, Config::default());
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert!(warnings[0].contains("`matching`"));
        assert!(warnings[1].contains("`max_suggestions`"));
        assert!(warnings[1].contains("-1"));
        assert!(warnings[2].contains("`case_sensitive`"));
        assert!(warnings[3].contains("`history_file`"));

        let (config, warnings) = Config::from_toml_str("matching = 1\nmax_suggestions = 4\n");
        assert_eq!(config.max_suggestions, 4);
        assert_eq!(config.matching, MatchingMode::Prefix);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn warns_about_unknown_keys_and_empty_history_file() {
        let (config, warnings) = Config::from_toml_str("max_sugestions = 4\nhistory_file = \"\"\n");
        assert_eq!(config, Config::default());
        assert_eq!(
            warnings,
            vec![
                "`history_file` is empty; ignoring it".to_owned(),
                "unknown key `max_sugestions` ignored".to_owned(),
            ]
        );
    }

    #[test]
    fn syntax_errors_use_defaults_and_report_the_location() {
        let (config, warnings) = Config::from_toml_str("max_suggestions = 4\nmatching = \n");
        assert_eq!(config, Config::default());
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].starts_with("TOML syntax error at line 2"),
            "{warnings:?}"
        );
    }

    #[test]
    fn config_candidates_respect_xdg_config_home() {
        let default = PathBuf::from("/home/me/.config/rrsreadline/config.toml");
        assert_eq!(environment().config_candidates(), vec![default.clone()]);
        let xdg = Environment {
            xdg_config_home: Some(PathBuf::from("/xdg")),
            ..environment()
        };
        assert_eq!(
            xdg.config_candidates(),
            vec![
                PathBuf::from("/xdg/rrsreadline/config.toml"),
                default.clone()
            ]
        );
        let same = Environment {
            xdg_config_home: Some(PathBuf::from("/home/me/.config")),
            ..environment()
        };
        assert_eq!(same.config_candidates(), vec![default.clone()]);
        let relative = Environment {
            xdg_config_home: Some(PathBuf::from("relative")),
            ..environment()
        };
        assert_eq!(relative.config_candidates(), vec![default]);
        assert!(Environment::default().config_candidates().is_empty());
        assert_eq!(Environment::default().config_path(), None);
    }

    #[test]
    fn config_path_prefers_an_existing_file() {
        let root = std::env::temp_dir().join(format!(
            "rrsreadline-config-path-test-{}",
            std::process::id()
        ));
        let env = Environment {
            home: Some(root.join("home")),
            xdg_config_home: Some(root.join("xdg")),
            xdg_data_home: None,
        };
        let xdg_file = root.join("xdg/rrsreadline/config.toml");
        let home_file = root.join("home/.config/rrsreadline/config.toml");

        assert_eq!(env.config_path(), Some(xdg_file.clone()));
        fs::create_dir_all(home_file.parent().unwrap()).unwrap();
        fs::write(&home_file, "").unwrap();
        assert_eq!(env.config_path(), Some(home_file));
        fs::create_dir_all(xdg_file.parent().unwrap()).unwrap();
        fs::write(&xdg_file, "").unwrap();
        assert_eq!(env.config_path(), Some(xdg_file));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn load_from_reports_file_status() {
        let directory =
            std::env::temp_dir().join(format!("rrsreadline-config-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");

        assert_eq!(load_from(None).status, ConfigStatus::NoPath);
        assert_eq!(load_from(Some(path.clone())).status, ConfigStatus::Missing);

        fs::write(&path, "max_suggestions = 2\nextra = 1\n").unwrap();
        let loaded = load_from(Some(path.clone()));
        assert_eq!(loaded.status, ConfigStatus::Loaded);
        assert_eq!(loaded.config.max_suggestions, 2);
        assert_eq!(loaded.warnings.len(), 1);

        fs::write(&path, "= broken").unwrap();
        let loaded = load_from(Some(path.clone()));
        assert_eq!(loaded.status, ConfigStatus::Invalid);
        assert_eq!(loaded.config, Config::default());

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn expands_tilde_only_with_a_home() {
        let env = environment();
        assert_eq!(env.expand_tilde("~"), Some(PathBuf::from("/home/me")));
        assert_eq!(
            env.expand_tilde("~/.zsh_history"),
            Some(PathBuf::from("/home/me/.zsh_history"))
        );
        assert_eq!(env.expand_tilde("/abs"), Some(PathBuf::from("/abs")));
        assert_eq!(
            env.expand_tilde("~other/x"),
            Some(PathBuf::from("~other/x"))
        );
        assert_eq!(Environment::default().expand_tilde("~/x"), None);
    }

    #[test]
    fn history_precedence_is_config_then_command_line_then_default() {
        let env = environment();
        let configured = Config {
            history_file: Some("~/configured".to_owned()),
            ..Config::default()
        };
        let location = resolve_history(&configured, Some("/from/histfile"), Shell::Zsh, &env);
        assert_eq!(location.source, HistorySource::Config);
        assert_eq!(location.path(), Some(Path::new("/home/me/configured")));

        let location = resolve_history(&Config::default(), Some("~/hist"), Shell::Zsh, &env);
        assert_eq!(location.source, HistorySource::CommandLine);
        assert_eq!(location.path(), Some(Path::new("/home/me/hist")));

        let location = resolve_history(&Config::default(), Some(""), Shell::Bash, &env);
        assert_eq!(location.source, HistorySource::Default);
        assert_eq!(location.path(), Some(Path::new("/home/me/.bash_history")));

        let location = resolve_history(&Config::default(), None, Shell::Zsh, &env);
        assert_eq!(location.source, HistorySource::Default);
        assert_eq!(location.path(), Some(Path::new("/home/me/.zsh_history")));
    }

    #[test]
    fn parses_shell_names() {
        assert_eq!(Shell::parse("zsh"), Some(Shell::Zsh));
        assert_eq!(Shell::parse("bash"), Some(Shell::Bash));
        assert_eq!(Shell::parse("fish"), Some(Shell::Fish));
        assert_eq!(Shell::parse("tcsh"), None);
        assert_eq!(Shell::Bash.history_format(), HistoryFormat::Bash);
        assert_eq!(Shell::Fish.history_format(), HistoryFormat::Fish);
    }

    #[test]
    fn parses_fuzzy_matching() {
        let (config, warnings) = Config::from_toml_str("matching = \"fuzzy\"\n");
        assert_eq!(config.matching, MatchingMode::Fuzzy);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(MatchingMode::Fuzzy.name(), "fuzzy");
    }

    #[test]
    fn fish_history_defaults_to_xdg_data_home() {
        let env = environment();
        let location = resolve_history(&Config::default(), None, Shell::Fish, &env);
        assert_eq!(location.source, HistorySource::Default);
        assert_eq!(
            location.path(),
            Some(Path::new("/home/me/.local/share/fish/fish_history"))
        );

        let xdg = Environment {
            xdg_data_home: Some(PathBuf::from("/data")),
            ..environment()
        };
        let location = resolve_history(&Config::default(), None, Shell::Fish, &xdg);
        assert_eq!(location.path(), Some(Path::new("/data/fish/fish_history")));

        let relative = Environment {
            xdg_data_home: Some(PathBuf::from("data")),
            ..environment()
        };
        let location = resolve_history(&Config::default(), None, Shell::Fish, &relative);
        assert_eq!(
            location.path(),
            Some(Path::new("/home/me/.local/share/fish/fish_history"))
        );

        // An explicit path (the integration's) still wins.
        let location = resolve_history(&Config::default(), Some("/h"), Shell::Fish, &xdg);
        assert_eq!(location.path(), Some(Path::new("/h")));
    }
}
