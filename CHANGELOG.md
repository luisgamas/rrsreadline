# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `rrsreadline suggest` protocol v2 (backward compatible): `--null` prints
  NUL-terminated records and includes multi-line commands, and
  `--display-width N` appends a 0x1F separator and a single-line,
  terminal-safe rendering at most N columns wide. See
  `docs/ARCHITECTURE.md`.
- `matching = "fuzzy"`: ordered-subsequence matching ranked by match quality
  and recency.
- `--shell fish` for `suggest` and `doctor` reads Fish history.
- `suggest` reads the history backwards and stops as soon as it has enough
  suggestions, so prefix/contains lookups no longer depend on history size.
- `rrsreadline doctor [--shell zsh|bash] [--history-file PATH]` reports the
  configuration file and its warnings, the effective settings, the history
  file in use with its entry count, and whether the locale is UTF-8. It exits
  with status 1 when it finds errors.
- `rrsreadline suggest` accepts `--history-file PATH` and `--`, with options in
  any order (also as `--option=value`). `suggest <query>` and
  `suggest --shell bash <query>` keep working.
- The configuration file is read from
  `$XDG_CONFIG_HOME/rrsreadline/config.toml` when it exists, otherwise from
  `~/.config/rrsreadline/config.toml`.
- Static musl Linux binaries for x86_64 and aarch64. The installer prefers
  them and falls back to the glibc archives of releases up to v0.1.6.
- Zsh: arrows in application cursor mode and terminfo `kcuu1`/`kcud1`, the
  `viins` keymap, Ctrl-G, and `RRSREADLINE_BIND_ESCAPE=0` to leave Escape
  unbound.
- Bash: the list scrolls into view when the prompt is at the bottom of the
  terminal, and long suggestions are truncated to the terminal width.
- Bash: non-ASCII input (UTF-8 locales), Delete and the Readline kill
  commands (Ctrl-W, Ctrl-U, Ctrl-K, Alt-D, Alt-Backspace) refresh the list.
- Both shells use a `>` marker instead of `❯` when the locale is not UTF-8.
- `CHANGELOG.md`.

### Changed

- Enter or Tab on a highlighted suggestion puts it in the line without running
  it, in both shells (Bash used to run it). The list stays hidden until the
  line is edited (in Zsh it used to reappear for the accepted text).
- Running a command, Ctrl-C, Ctrl-G or Enter on an empty line erases the list
  before any output, so command output is never mixed with suggestions.
- The shell integrations pass `$HISTFILE` to the binary. The history file is
  chosen in this order: `history_file` from the configuration, then
  `$HISTFILE`, then `~/.zsh_history` or `~/.bash_history`.
- The typed text itself is never suggested.
- Invalid configuration values are still ignored individually, but unknown
  keys, wrong types and syntax errors are now reported by `doctor`.
- `suggest` prints nothing and succeeds when the history file does not exist;
  an unknown shell is a usage error (exit status 2).
- Zsh: requires Zsh 5.3 or newer. Hooks are registered with
  `add-zle-hook-widget`, and keys fall back to the widget they were bound to
  before (for example oh-my-zsh's `up-line-or-beginning-search`). Suggestions
  are fetched once per query, so moving through the list does not rerun the
  binary. An existing `TRAPINT` function is chained. Escape (`emacs` keymap
  only), F2 and Shift-Tab are bound only when they are free.
- Bash: requires Bash 4.4 or newer (tested with 4.4 to 5.3); the generated
  script and the installer now check for it and older Bash prints a warning
  instead of loading a broken integration. With the list
  hidden or empty, Up/Down run the Readline command the arrows were bound to
  before, so commands from the current session are available. Keys that arrive
  together and bracketed paste run the binary once. `PROMPT_COMMAND` is
  extended as a string or a Bash 5.1+ array, keeping `$?`.
- Release archives are built only after the test suite passes; macOS archives
  are built on `macos-15`.
- The minimum supported Rust version is declared as 1.88.

### Fixed

- A history line with invalid UTF-8 no longer makes the whole history
  unusable; such entries are skipped.
- Zsh history entries with non-ASCII characters (metafied bytes) are decoded
  correctly, and multi-line commands are no longer suggested as fragments.
- Bash `HISTTIMEFORMAT` timestamp lines are no longer suggested.
- Zsh: the integration no longer replaces other plugins' `zle-line-pre-redraw`
  hooks or the `accept-line`, `up-line-or-history` and
  `down-line-or-history` widgets.
- Bash: the first suggestion row no longer remains on screen above the output
  of the command that was run.

### Removed

- Bash: the `DEBUG` trap, and the changes to `bind-tty-special-chars` and
  `keyseq-timeout`. A lone Escape now waits for Readline's default
  `keyseq-timeout`; see the README to shorten it.
- glibc (`-unknown-linux-gnu`) Linux release archives, replaced by static musl
  archives.
- Library API: the unused `state` module and `Config::load`.

## [0.1.6] - 2026-09-14

Earlier releases are listed on the
[GitHub releases page](https://github.com/luisgamas/rrsreadline/releases).

[Unreleased]: https://github.com/luisgamas/rrsreadline/compare/v0.1.6...HEAD
[0.1.6]: https://github.com/luisgamas/rrsreadline/releases/tag/v0.1.6
