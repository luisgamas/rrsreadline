# rRsReadLine

Rust-based shell history suggestions with a shell-independent core.

The project separates the suggestion engine from shell-specific integrations.
Spanish documentation is available in [`README.es.md`](README.es.md).

## Status

The core engine and the Zsh/ZLE and Bash/Readline integrations are functional.
The Unix integrations are validated on macOS and Linux through local and CI
tests. Windows remains intentionally deferred because PSReadLine already
provides this experience.

## Compatibility

| Component | Status |
| --- | --- |
| Rust suggestion engine | Portable by design |
| macOS + Zsh | Validated |
| Linux + Zsh | Validated in CI |
| Bash 4+ | Validated on macOS and Linux |
| Fish | Planned |
| PowerShell/Windows | PSReadLine is the existing recommended alternative |

## Goals

- Suggest commands from shell history while typing.
- Navigate suggestions with the arrow keys.
- Accept or cancel a suggestion without losing the current buffer.
- Keep the core independent from any particular shell or operating system.
- Provide separate adapters for Zsh, Bash, Fish, and PowerShell.

## Windows scope

rRsReadLine focuses on macOS and Linux. Windows already has a mature shell
history and prediction solution in PSReadLine, so a native rRsReadLine Windows
adapter is intentionally deferred. The core remains portable so a future
Windows integration can be added if a native implementation becomes useful.

## Installation

### Prebuilt binary

The installer detects your parent shell, downloads the release binary for
macOS or Linux, verifies its SHA-256 checksum, installs it into
`~/.local/bin`, and configures the shell startup file without requiring Rust:

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh
```

Open a new terminal after installation. The installer adds an idempotent,
marked block to `~/.zshrc` for Zsh, `~/.bashrc` for Bash on Linux, or
`~/.bash_profile` for Bash on macOS. It creates a
`<startup-file>.rrsreadline.bak` backup before the first modification and never
adds a second integration block.

Use `--shell zsh` or `--shell bash` when automatic detection is unavailable.
Use `--no-config` to install only the binary. Set `RRSREADLINE_VERSION=vX.Y.Z`
to install a specific release or `RRSREADLINE_INSTALL_DIR=/custom/path` to
choose another destination:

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

Developers with Rust can install the latest source directly:

```sh
cargo install --git https://github.com/luisgamas/rrsreadline --locked
```

## Try it with Zsh

Build the binary and evaluate the integration in the current Zsh session:

```sh
cargo build --release
eval "$(./target/release/rrsreadline init zsh)"
```

To enable it permanently, add the following to `~/.zshrc` using the absolute
path to the binary:

```sh
eval "$(/absolute/path/to/rrsreadline/target/release/rrsreadline init zsh)"
```

While you type, a list below the prompt shows history suggestions for the
text before the cursor:

- Up/Down highlight an item (`❯`, or `>` when the locale is not UTF-8). The
  buffer does not change until you accept the item with Enter or Tab.
- After accepting, the buffer holds the item, the cursor is at its end and the
  list disappears. It stays hidden until you edit the line; any edit (typing,
  Backspace, Delete, ...) shows suggestions for the new text.
- Enter with nothing highlighted runs the command. The list is erased first,
  so the output starts on the row right after the prompt, and the next prompt
  starts without a list. Ctrl-C and Ctrl-G erase it as well.
- Escape hides the list and returns Up/Down to native history navigation; F2
  toggles the list without changing the buffer. Tab keeps Zsh's native
  command, path, and file completion when nothing is highlighted.

The integration requires Zsh 5.3 or newer. Evaluate it near the end of
`~/.zshrc`, after frameworks and plugins (oh-my-zsh, zsh-autosuggestions,
prompt themes):

- Its `zle-line-init`, `zle-line-pre-redraw` and `zle-line-finish` hooks are
  registered with `add-zle-hook-widget`, so hooks from other plugins keep
  running.
- No standard widget is redefined. When the list is hidden, Up/Down, Enter and
  Tab run the widget the key was bound to before (for example oh-my-zsh's
  `up-line-or-beginning-search`).
- Keys are bound in the `emacs` and `viins` keymaps, for normal and
  application cursor mode arrows (`^[[A`/`^[OA`, and terminfo's `kcuu1`/`kcud1`).
- Suggestions are read from `$HISTFILE` and fetched once per query: moving
  through the list does not run `rrsreadline` again.
- Ctrl-C does not run `zle-line-finish`, so a `TRAPINT` function erases the
  list. An existing `TRAPINT` function keeps running; one defined after the
  integration replaces it, and a `trap '...' INT` string is left untouched.

Escape is bound in the `emacs` keymap only when it is free. Because Escape also
starts Alt/Meta key sequences, Zsh waits `KEYTIMEOUT` (0.4 s by default) after
a lone Escape before hiding the list; rrsreadline does not change
`KEYTIMEOUT`. Set `RRSREADLINE_BIND_ESCAPE=0` before the `eval` line to leave
Escape unbound and use F2 instead. In vi insert mode Escape keeps switching to
command mode, where the list is hidden.

Optional configuration is read from
`$XDG_CONFIG_HOME/rrsreadline/config.toml` when that file exists, otherwise from
`~/.config/rrsreadline/config.toml` (for both Zsh and Bash). Every key is
optional:

```toml
matching = "prefix"        # or "contains"
max_suggestions = 10
case_sensitive = false
# history_file = "~/.zsh_history"
```

The default is 10 suggestions. Set `max_suggestions` to change the limit.
After changing this value, re-evaluate `rrsreadline init bash` in Bash.
An invalid value falls back to its default instead of discarding the file.

The history file is chosen in this order: `history_file` from the
configuration file if set, then the file passed by the shell integration with
`--history-file` (the shell's `$HISTFILE`), then `~/.zsh_history` or
`~/.bash_history`. Leave `history_file` unset unless you need to override
`$HISTFILE`. Multi-line commands are never suggested.

Run `rrsreadline doctor` to check the configuration file (including warnings
about unknown keys or invalid values), the effective settings, the history file
in use and the locale:

```sh
rrsreadline doctor --shell zsh --history-file "$HISTFILE"
```

## Bash

The Bash adapter requires Bash 4 or newer because it uses writable
`READLINE_LINE` and `READLINE_POINT` variables. The Bash 3.2 shipped with
macOS is too old for full integration. Install a current Bash with Homebrew:

```sh
brew install bash
```

Then start that Bash and evaluate:

```sh
eval "$(rrsreadline init bash)"
```

Use Up/Down to navigate suggestions and Enter to submit the selected command.
Press Escape to hide predictions and return Up/Down to native history
navigation. Tab remains Bash's native command,
path, and file completion key.

## Development

The minimum supported Rust version (MSRV) is 1.88.

```sh
cargo test --all-targets --locked -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo deny check   # requires cargo-deny
```

On Unix systems, `cargo test` runs Bash and Zsh pseudo-terminal integration
tests. Bash tests require Bash 4+ and Zsh tests require `zsh` on `PATH`; they
run with a temporary `HOME` and a UTF-8 locale, independent of your own shell
configuration. The shared harness lives in `tests/common/mod.rs`.
GitHub Actions runs these checks on macOS and Linux, plus an MSRV check,
`cargo-deny` (advisories, licenses, bans and sources) and a build of every
release target.

The architecture and implementation roadmap are documented in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and
[`docs/ROADMAP.md`](docs/ROADMAP.md).

## License

MIT. See [`LICENSE`](LICENSE).
