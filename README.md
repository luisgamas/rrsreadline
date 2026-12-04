# rRsReadLine

Rust-based shell history suggestions for Zsh and Bash, with a
shell-independent core.

The project separates the suggestion engine from shell-specific integrations.
Spanish documentation is available in [`README.es.md`](README.es.md). Notable
changes are listed in [`CHANGELOG.md`](CHANGELOG.md).

## Status

The core engine and the Zsh/ZLE and Bash/Readline integrations are functional
on macOS and Linux and are covered by pseudo-terminal tests in CI. Windows is
intentionally deferred because PSReadLine already provides this experience.

## Compatibility

| Component | Status |
| --- | --- |
| Rust suggestion engine | Portable by design |
| Zsh 5.3+ on macOS and Linux | Supported; tested in CI |
| Bash 4.4+ on macOS (Homebrew) and Linux | Supported; tested in CI and with Bash 4.4 to 5.3. Bash 4.0 to 4.3 are untested |
| Bash 3.2 shipped with macOS | Not supported |
| Prebuilt binaries | macOS x86_64 and arm64; Linux x86_64 and aarch64 (static musl, no glibc dependency) |
| Fish 4.0+ on macOS and Linux | Supported; tested in CI (fish 4 from Homebrew and the fish-shell/release-4 PPA) and with fish 4.0, 4.3 and 4.9. Fish 3.x is not supported |
| PowerShell/Windows | Deferred; PSReadLine is the recommended alternative |

## Goals

- Suggest commands from shell history while typing.
- Navigate suggestions with the arrow keys.
- Accept or cancel a suggestion without losing the current buffer.
- Keep the core independent from any particular shell or operating system.
- Provide separate adapters for Zsh, Bash and, later, Fish.

## Windows scope

rRsReadLine focuses on macOS and Linux. Windows already has a mature shell
history and prediction solution in PSReadLine, so a native rRsReadLine Windows
adapter is intentionally deferred. The core remains portable so a future
Windows integration can be added if a native implementation becomes useful.

## Installation

### Prebuilt binary

The installer detects your parent shell, downloads the release archive for
macOS or Linux (static musl binaries on Linux), verifies its SHA-256 checksum,
installs the binary into `~/.local/bin`, and configures the shell startup file
without requiring Rust:

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh
```

Open a new terminal after installation. The installer adds an idempotent,
marked block (`# >>> rrsreadline initialize >>>`) to `~/.zshrc` for Zsh,
`~/.bashrc` for Bash on Linux, or `~/.bash_profile` for Bash on macOS. For
Fish it writes the same block to `~/.config/fish/conf.d/rrsreadline.fish`
(under `$XDG_CONFIG_HOME` when it is set). It
creates a `<startup-file>.rrsreadline.bak` backup before the first
modification and never adds a second integration block (for Fish, also not
when `config.fish` already loads rrsreadline). If the `bash` on
`PATH` is older than Bash 4, or `fish` is older than 4.0, the binary is
installed but the startup file is left unchanged.

Installer options:

- `--shell zsh`, `--shell bash` or `--shell fish` when automatic
  detection is unavailable; `--shell none` or `--no-config` to install only
  the binary.
- `RRSREADLINE_VERSION=vX.Y.Z` installs a specific release (releases up to
  v0.1.6 only have glibc Linux archives, which the installer picks
  automatically).
- `RRSREADLINE_INSTALL_DIR=/custom/path` chooses another destination.

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh -s -- --shell zsh
```

### Installation safety

The installer uses HTTPS, verifies the downloaded release archive against the
published SHA-256 checksums before installing it, writes only to the selected
binary directory and shell startup file, creates a backup before the first
startup-file change, and does not require `sudo`. The default command executes
the installer script from the repository's `main` branch; review or pin the
script and release in audited environments instead of using an unpinned
`curl | sh` command.

### Build from source

Developers with Rust (1.88 or newer) can install the latest source directly:

```sh
cargo install --git https://github.com/luisgamas/rrsreadline --locked
```

Or build a checkout and try it in the current session:

```sh
cargo build --release
eval "$(./target/release/rrsreadline init zsh)"   # or: init bash
./target/release/rrsreadline init fish | source  # in fish
```

### Manual setup

Without the installer, add one line near the end of the startup file, after
frameworks and plugins:

```sh
eval "$(rrsreadline init zsh)"    # ~/.zshrc
eval "$(rrsreadline init bash)"   # ~/.bashrc (~/.bash_profile for macOS login shells)
```

For Fish, add this to `~/.config/fish/config.fish` or to a file in
`~/.config/fish/conf.d/`:

```fish
rrsreadline init fish | source
```

Use the absolute path of the binary if it is not on `PATH`. The generated
script calls the binary by the absolute path it was generated from.

To uninstall, remove the marked block (or the `eval` line) from the startup
file and delete `~/.local/bin/rrsreadline`.

## How the suggestion list behaves

Both shells share the same model:

- **Typing** shows a list below the prompt with history entries that match the
  text before the cursor, newest first and without duplicates. An entry equal
  to the typed text is never suggested.
- **Up/Down** highlight an item (`❯`, or `>` when the locale is not UTF-8).
  The list wraps around.
- **Enter or Tab** on a highlighted item accepts it into the line **without
  running it**: the line holds the item, the cursor is at its end and the list
  disappears. Press Enter again to run it.
- **Editing the line** (typing, Backspace, Delete, ...) brings the list back
  for the new text.
- **Executing** a line (Enter with nothing highlighted), **Ctrl-C**,
  **Ctrl-G** and **Enter on an empty line** erase the list first, so command
  output is never mixed with suggestions and the next prompt starts without a
  list.
- **Escape** hides the list. While it is hidden, or when there are no
  suggestions, Up/Down run the native history command the keys were bound to
  before (for example `up-line-or-beginning-search` in Zsh or
  `history-search-backward` from `~/.inputrc` in Bash).
- **Tab** with nothing highlighted keeps the shell's native completion.
- **F2** toggles the list without changing the line (Zsh only).

Suggestions are read from the shell's `$HISTFILE`; rrsreadline never writes to
it. Multi-line commands are never suggested.

Differences between the shells:

| | Zsh | Bash |
| --- | --- | --- |
| Highlighting an item | The line is unchanged until the item is accepted | The item is previewed in the line; typing or Backspace continues from the text you had typed |
| F2 | Toggles the list (bound only when free) | Not bound |
| Ctrl-P/Ctrl-N | Native | Same as Up/Down |
| Escape | Bound in the `emacs` keymap when free | Bound in the current keymap |
| vi mode | `viins` is supported; the list is hidden in `vicmd` | Only the current keymap (normally `emacs`) is bound |
| Long suggestions | Wrapped by ZLE | Truncated to the terminal width; the list is shortened to fit the rows below the prompt |

## Zsh

The integration requires Zsh 5.3 or newer (older versions print an error and
nothing is bound). Evaluate it near the end of `~/.zshrc`, after frameworks and
plugins (oh-my-zsh, zsh-autosuggestions, prompt themes):

- Its `zle-line-init`, `zle-line-pre-redraw` and `zle-line-finish` hooks are
  registered with `add-zle-hook-widget`, so hooks from other plugins keep
  running.
- No standard widget is redefined. When the list is hidden, Up/Down, Enter and
  Tab run the widget the key was bound to before.
- Keys are bound in the `emacs` and `viins` keymaps, for normal and
  application cursor mode arrows (`^[[A`/`^[OA`, and terminfo's
  `kcuu1`/`kcud1`). Shift-Tab is bound to `reverse-menu-complete` only when
  it is free.
- Suggestions are fetched once per query, terminal width and prompt: moving
  through the list does not run `rrsreadline` again. After the terminal is
  resized, the list is fetched again for the new width on the next key.
- Each row shows a one-line rendering of the command that never wraps: long
  commands are cut to the terminal width with `…` (wide CJK characters count
  as two columns), and multi-line commands (`for … do … done`) are shown with
  ` ↵ ` between their lines (`...` and ` \n ` when the locale is not UTF-8).
  Accepting an item always inserts the full command; a multi-line command
  becomes a multi-line line that Enter runs as usual.
- The list only uses the rows below the prompt and the line being edited, and
  scrolls to keep the highlighted item visible. The prompt height is
  estimated from `PS1` with its `%` escapes expanded; with `PROMPT_SUBST`,
  unexpanded `$(...)` text counts as if it were printed, so the list may be
  shorter than it could be in very small terminals.
- Ctrl-C does not run `zle-line-finish`, so a `TRAPINT` function erases the
  list. An existing `TRAPINT` function keeps running; one defined after the
  integration replaces it, and a `trap '...' INT` string is left untouched.

Because Escape also starts Alt/Meta key sequences, Zsh waits `KEYTIMEOUT`
(0.4 s by default) after a lone Escape before hiding the list; rrsreadline
does not change `KEYTIMEOUT`. Set `RRSREADLINE_BIND_ESCAPE=0` before the `eval`
line to leave Escape unbound and use F2 instead. In vi insert mode Escape keeps
switching to command mode, where the list is hidden.

## Bash

The Bash adapter requires Bash 4.4 or newer because it uses `bind -x` with
writable `READLINE_LINE` and `READLINE_POINT` and expands the prompt with
`${PS1@P}`. It is tested with Bash 4.4, 5.0, 5.1, 5.2 and 5.3; 4.0 to 4.3 are
untested. The Bash 3.2 shipped with macOS is too old: the generated script
prints a warning and leaves it unchanged, and the installer skips the Bash
startup file. Install a current Bash
with Homebrew and use it as your shell:

```sh
brew install bash
```

Details and side effects:

- The list has one row per suggestion (up to `max_suggestions`, read at every
  lookup, so configuration changes apply without evaluating the integration
  again). It only uses the rows below the line and scrolls to keep the
  highlighted item visible. When the prompt is near the bottom of the
  terminal, the terminal scrolls so that the list is visible. The prompt width
  is computed once per prompt from `${PS1@P}`, which runs command
  substitutions in `PS1` one extra time.
- Each row shows a one-line rendering of the command that never wraps: long
  commands are cut to the terminal width with `…` (wide CJK characters count
  as two columns), and multi-line commands are shown with ` ↵ ` between their
  lines (`...` and ` \n ` when the locale is not UTF-8). Up/Down preview and
  Enter/Tab accept the full command; a multi-line command is displayed by
  Readline on several rows and Enter runs it as usual. The width follows
  `COLUMNS`, so after the terminal is resized the list is fetched again for
  the new width.
- Keys that arrive together (fast typing, or a paste without bracketed paste)
  run `rrsreadline` once for the whole burst. A bracketed paste is inserted by
  Readline itself; the list reappears at the next key.
- `PROMPT_COMMAND` (a string or, in Bash 5.1+, an array) is extended, not
  replaced, and `$?` is preserved for the commands already in it. No `DEBUG`
  trap is installed and Readline variables such as `bind-tty-special-chars`
  and `keyseq-timeout` are not changed.
- Bash waits `keyseq-timeout` (0.5 s by default) after a lone Escape before
  hiding the list, because Escape also starts other key sequences. Add
  `bind 'set keyseq-timeout 50'` to `~/.bashrc` for a faster Escape (Meta keys
  typed as Escape followed by a key then need to be typed quickly).
- Printable keys, Backspace, Enter, Tab (while an item is highlighted),
  Up/Down, Escape and Ctrl-G are rebound in the `emacs` and `vi-insert`
  keymaps, and Ctrl-P/Ctrl-N where they run `previous-history`/`next-history`
  (in `vi-insert` they keep `menu-complete`). Because Backspace is no longer `backward-delete-char`, it ends a Ctrl-R
  incremental search instead of editing the search string. Ctrl-W, Ctrl-U,
  Ctrl-K, Alt-D, Alt-Backspace and Delete still run their Readline commands
  and refresh the list, but consecutive kills are no longer appended to a
  single kill-ring entry.
- Non-ASCII input refreshes the list in UTF-8 locales when Readline's
  `convert-meta` is off.
- vi mode (`set -o vi`, before or after the `eval` line) is supported: the
  list works in insert mode, and Escape hides it and then switches to command
  mode as usual. The `vi-command` keymap is not changed, so `k`/`j` and
  Up/Down there run native history. Text typed in insert mode is inserted by
  the adapter, so `.` does not repeat it.

## Fish

The Fish adapter requires fish 4.0 or newer (fish 3.x prints a message and
nothing is changed). Fish has no equivalent to Zsh's `POSTDISPLAY` and no hook
that runs after each edit, so the adapter wraps key bindings and draws the
list itself:

- At the first prompt (after fish has loaded its key bindings, including
  `fish_user_key_bindings`), every binding of the editing mode is wrapped: the
  `default` mode, or `insert` with `fish_vi_key_bindings` or
  `fish_hybrid_key_bindings`. The wrapper is a user binding that erases the
  list, runs the key's original commands and draws the list for the new line.
  Fish's presets are never modified; `bind --user` shows the wrappers. When
  the bindings change (another key binding style, or a binding added later),
  they are wrapped again at the next prompt and the previous user bindings
  are restored first.
- Up/Down, Enter, Tab and Escape (and other keys bound to `cancel`, like
  Ctrl-G) act on the list when it is visible; otherwise they run the commands
  they had before, for example `up-or-search` or a custom
  `history-prefix-search-backward`. Tab with nothing highlighted opens fish's
  completion pager, which replaces the list until it closes.
- The list is drawn with terminal escapes below the line, limited to the rows
  below the prompt (measured by running `fish_prompt` once per prompt) and
  scrolling with the highlight. Rows use the same one-line rendering as the
  other shells (`…`, ` ↵ `); accepting inserts the full command, and a
  multi-line command becomes a multi-line line.
- Executing a line, Ctrl-C and an empty Enter erase the list first. A
  `fish_preexec` handler and a `fish_prompt` handler erase anything left
  behind by a line that ended in another way.
- History comes from the current session's file:
  `$XDG_DATA_HOME/fish/<session>_history` (default
  `~/.local/share/fish/fish_history`), where the session is `$fish_history`
  (`fish` by default). Fish writes it after every command, so new commands
  are suggested right away.
- Fish's own autosuggestions (the grey text after the cursor) are turned off
  (`set -g fish_autosuggestion_enabled 0`): they are computed in the
  background and a long one would wrap onto the row where the list is drawn,
  and the list already shows the same history. Set the variable back to `1`
  after the `rrsreadline init fish | source` line to keep both.
- A full repaint of the prompt (for example from an asynchronous prompt or a
  `commandline -f repaint`) erases the list until the next key. A bracketed
  paste is inserted by fish itself; the list follows at the next key.
- In fish 4.0.0 to 4.0.8, a fish bug makes the generic binding loop when it
  runs a shell command, so there the printable ASCII keys are wrapped one by
  one and other characters update the list at the next key.

## Configuration

Configuration is optional and shared by both shells. It is read from
`$XDG_CONFIG_HOME/rrsreadline/config.toml` when that file exists, otherwise
from `~/.config/rrsreadline/config.toml`. Every key is optional:

```toml
matching = "prefix"        # or "contains", "fuzzy"
max_suggestions = 10
case_sensitive = false
# history_file = "~/.zsh_history"
```

An invalid value falls back to its default instead of discarding the file,
and unknown keys are ignored; `rrsreadline doctor` reports both. Changes apply
from the next suggestion lookup.

The history file is chosen in this order:

1. `history_file` from the configuration file, if set (`~` is expanded).
2. The shell's `$HISTFILE`, which the integration passes with
   `--history-file`.
3. `~/.zsh_history` or `~/.bash_history`.

Leave `history_file` unset unless you need to override `$HISTFILE`.

## Troubleshooting

Run `rrsreadline doctor` to check the configuration file (including warnings
about unknown keys or invalid values), the effective settings, the history
file in use with its number of entries, and the locale. It exits with status 1
when it finds errors. Pass the same history file the integration uses:

```sh
rrsreadline doctor --shell zsh --history-file "$HISTFILE"
rrsreadline doctor --shell bash --history-file "$HISTFILE"
rrsreadline doctor --shell fish   # in fish
```

Common issues:

- **No suggestions for recent commands.** The list reads the history file, and
  shells usually write it when they exit. Use `setopt INC_APPEND_HISTORY` (or
  `SHARE_HISTORY`) in Zsh, or add `history -a` to `PROMPT_COMMAND` before the
  `eval` line in Bash, to make commands available right away.
- **Nothing happens in Bash on macOS.** Check `bash --version`; the system Bash
  3.2 is not supported.
- **`>` instead of `❯`.** The locale is not UTF-8; `doctor` shows the
  effective `LC_ALL`/`LC_CTYPE`/`LANG`.
- **Up/Down lost a custom history widget.** rrsreadline falls back to the
  binding that existed when the integration was evaluated, so evaluate it after
  plugins and key bindings.
- **Escape feels slow.** See `KEYTIMEOUT` (Zsh) and `keyseq-timeout` (Bash)
  above.

## Development

The minimum supported Rust version (MSRV) is 1.88.

```sh
cargo test --all-targets --locked -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo deny check   # requires cargo-deny
```

On Unix systems, `cargo test` also runs Bash, Zsh and Fish integration tests in a
pseudo-terminal and checks the rendered screen with the `vt100` terminal
emulator. They run with a temporary `HOME` and a UTF-8 locale, independent of
your own shell configuration. Zsh tests require `zsh` on `PATH`; Bash tests
are skipped when the `bash` on `PATH` is older than 4.4, so put a Homebrew
Bash first on `PATH` on macOS. Fish tests are skipped without fish 4.0 or
newer on `PATH` (`brew install fish`, or the `ppa:fish-shell/release-4` PPA on
Ubuntu); set `RRSREADLINE_TEST_FISH` to test another fish binary and
`RRSREADLINE_REQUIRE_FISH=1` to fail instead of skipping, as CI does. The
shared harness lives in `tests/common/mod.rs`; it answers the terminal
queries fish sends at startup.

### Try it / Before-after showcase

`scripts/try.sh` builds the current checkout and starts your shell with it in
a temporary sandbox that is deleted on exit. Your startup file is loaded
without its rrsreadline block (so your prompt and plugins stay), history comes
from a copy of your history file, and the installed binary, your startup files
and your real history are never modified:

```sh
scripts/try.sh                          # this checkout, in Zsh
scripts/try.sh --version v0.1.6         # a release, to compare in another window
scripts/try.sh --shell bash --history demo
scripts/try.sh --shell fish --history demo
scripts/try.sh --command 'rrsreadline doctor'   # non-interactive
```

Releases are downloaded for the host, checked against the release's SHA-256
checksums and cached in `~/.cache/rrsreadline-try/`. `--install` copies the
build over `~/.local/bin/rrsreadline` after backing up the current binary, and
`--restore` puts the latest backup back; both ask for confirmation and never
edit startup files. See `scripts/try.sh --help`.

`scripts/showcase.sh` compares v0.1.6 (or `--before PATH`) with this checkout
(or `--after PATH`): every scenario in `examples/showcase/scenarios.rs` runs in
a real shell inside a pseudo-terminal with both binaries, and the screens are
written side by side to `target/showcase/index.html` (self-contained, in
Spanish), with a summary in `report.md`. Each scenario checks that the "after"
screen shows the improvement and the "before" screen does not. Use `--open` to
open the report, `--only ID` to run some scenarios and `--list` to list them.
Bash scenarios need Bash 4.4+ (Homebrew Bash is found automatically on macOS).
To add a scenario, follow the comment at the top of `scenarios.rs`.

GitHub Actions runs these checks on Ubuntu and macOS (with Homebrew Bash),
plus an MSRV check, `cargo-deny` (advisories, licenses, bans and sources) and
a build of every release target. Pushing a `v*` tag runs the tests, builds the
release archives and publishes them with a checksum file. Dependabot keeps
Cargo and GitHub Actions dependencies up to date.

The architecture and implementation roadmap are documented in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and
[`docs/ROADMAP.md`](docs/ROADMAP.md). See [`CHANGELOG.md`](CHANGELOG.md) for
release notes.

## License

MIT. See [`LICENSE`](LICENSE).
