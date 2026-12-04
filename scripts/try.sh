#!/bin/sh
# Try an rrsreadline build in a disposable sandbox, without touching the
# installed binary, the shell startup files or the real history file.
#
#   scripts/try.sh                         # build this checkout, try it in Zsh
#   scripts/try.sh --version v0.1.6        # the same sandbox with a release
#   scripts/try.sh --shell bash --history demo
#   scripts/try.sh --command 'rrsreadline --version'   # non-interactive
#   scripts/try.sh --install | --restore   # replace/restore ~/.local/bin/rrsreadline
#
# See `scripts/try.sh --help` for every option.

set -eu

repository="${RRSREADLINE_REPOSITORY:-luisgamas/rrsreadline}"
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
root_dir=$(dirname -- "$script_dir")
home_dir="${HOME:?HOME must be set}"
cache_root="${RRSREADLINE_TRY_CACHE:-${XDG_CACHE_HOME:-$home_dir/.cache}/rrsreadline-try}"
install_dir="${RRSREADLINE_INSTALL_DIR:-$home_dir/.local/bin}"

shell_name=
version=main
history_mode=mine
action=try
assume_yes=0
keep_sandbox=0
try_command="${RRSREADLINE_TRY_COMMAND:-}"

usage() {
    cat <<'EOF'
Usage: scripts/try.sh [options]

Starts an interactive shell that uses an rrsreadline build, inside a
temporary sandbox that is removed on exit. Your startup files are loaded
without their rrsreadline block, history comes from a copy, and the
installed binary is not touched.

Options:
  --shell zsh|bash|fish   Shell to start (default: your login shell, or zsh).
  --version VERSION       main (default): build this checkout with
                          `cargo build --release --locked`.
                          vX.Y.Z: download that release for this host
                          (SHA-256 verified, cached in ~/.cache/rrsreadline-try;
                          falls back to building the tag from source).
                          PATH: use an existing binary.
  --history mine|demo     mine (default): a copy of your history file.
                          demo: a curated history (git, cargo, docker, a
                          long command, accents, CJK, a multi-line loop).
  --command CMD           Run CMD in the sandboxed shell and exit instead of
                          starting an interactive session (also
                          RRSREADLINE_TRY_COMMAND). Fails if the real history
                          file changed.
  --keep                  Keep the sandbox directory on exit.
  --print-binary          Resolve VERSION, print the binary path and exit.
  --install               Copy the binary over ~/.local/bin/rrsreadline after
                          backing up the current one. Shell startup files are
                          never edited.
  --restore               Put the most recent backup made by --install back.
  --yes                   Do not ask for confirmation (--install/--restore).
  -h, --help              Show this help.

Environment:
  RRSREADLINE_TRY_HISTFILE  History file to copy for --history mine.
  RRSREADLINE_TRY_BASH      Bash 4.4+ binary to use.
  RRSREADLINE_TRY_FROM_SOURCE=1  Build release tags from source instead of
                            downloading them.
  RRSREADLINE_INSTALL_DIR   Directory used by --install/--restore.
EOF
}

die() {
    printf 'try.sh: %s\n' "$*" >&2
    exit 1
}

note() {
    printf '%s\n' "$*" >&2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --shell)
            [ "$#" -ge 2 ] || die '--shell requires zsh, bash or fish'
            shell_name=$2
            shift 2
            ;;
        --shell=*) shell_name=${1#*=}; shift ;;
        --version)
            [ "$#" -ge 2 ] || die '--version requires main, a release tag or a path'
            version=$2
            shift 2
            ;;
        --version=*) version=${1#*=}; shift ;;
        --history)
            [ "$#" -ge 2 ] || die '--history requires mine or demo'
            history_mode=$2
            shift 2
            ;;
        --history=*) history_mode=${1#*=}; shift ;;
        --command|-c)
            [ "$#" -ge 2 ] || die '--command requires a command'
            try_command=$2
            shift 2
            ;;
        --command=*) try_command=${1#*=}; shift ;;
        --keep) keep_sandbox=1; shift ;;
        --print-binary) action=print-binary; shift ;;
        --install) action=install; shift ;;
        --restore) action=restore; shift ;;
        --yes|-y) assume_yes=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *)
            printf 'try.sh: unknown option: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [ -z "$shell_name" ]; then
    case "${SHELL:-}" in
        */bash) shell_name=bash ;;
        */fish) shell_name=fish ;;
        *) shell_name=zsh ;;
    esac
fi
case "$shell_name" in
    zsh|bash|fish) ;;
    *) die "unsupported shell: $shell_name (use zsh, bash or fish)" ;;
esac
case "$history_mode" in
    mine|demo) ;;
    *) die "unsupported history: $history_mode (use mine or demo)" ;;
esac

# Quotes a value for POSIX shells, Bash, Zsh and Fish.
quote() {
    printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        die 'sha256sum or shasum is required'
    fi
}

# ---------------------------------------------------------------------------
# Resolving the binary to try: sets `binary` and `binary_label`.
# ---------------------------------------------------------------------------

build_checkout() {
    command -v cargo >/dev/null 2>&1 || die 'cargo is required to build this checkout'
    note "Building $root_dir (cargo build --release --locked)..."
    (cd "$root_dir" && cargo build --release --locked) >&2
    target_dir=${CARGO_TARGET_DIR:-$root_dir/target}
    case "$target_dir" in
        /*) ;;
        *) target_dir=$root_dir/$target_dir ;;
    esac
    binary=$target_dir/release/rrsreadline
    [ -x "$binary" ] || die "the build did not produce $binary"
    describe=$(git -C "$root_dir" describe --tags --always --dirty 2>/dev/null || true)
    binary_label="checkout ${describe:-$root_dir}"
}

# Prints the release targets for this host, preferred first.
host_targets() {
    case "$(uname -s):$(uname -m)" in
        Darwin:x86_64) echo x86_64-apple-darwin ;;
        Darwin:arm64|Darwin:aarch64) echo aarch64-apple-darwin ;;
        Linux:x86_64|Linux:amd64) echo x86_64-unknown-linux-musl x86_64-unknown-linux-gnu ;;
        Linux:aarch64|Linux:arm64) echo aarch64-unknown-linux-musl aarch64-unknown-linux-gnu ;;
        *) echo '' ;;
    esac
}

# Downloads release $1 into the cache, verifying its SHA-256. Returns 1 when
# no verified archive could be obtained.
download_release() {
    tag=$1
    command -v curl >/dev/null 2>&1 || { note 'curl is not available.'; return 1; }
    targets=$(host_targets)
    [ -n "$targets" ] || { note "No prebuilt binary for $(uname -s)/$(uname -m)."; return 1; }
    download_dir=$(mktemp -d "${TMPDIR:-/tmp}/rrsreadline-download.XXXXXX")
    base="https://github.com/$repository/releases/download/$tag"
    if ! curl --fail --silent --show-error --location \
        "$base/rrsreadline-checksums.txt" --output "$download_dir/checksums.txt"; then
        rm -rf "$download_dir"
        return 1
    fi
    archive=
    expected=
    for candidate in $targets; do
        expected=$(awk -v name="rrsreadline-$candidate.tar.gz" '$2 == name { print $1; exit }' \
            "$download_dir/checksums.txt")
        if [ -n "$expected" ]; then
            archive="rrsreadline-$candidate.tar.gz"
            break
        fi
    done
    if [ -z "$archive" ]; then
        note "Release $tag has no archive for this host."
        rm -rf "$download_dir"
        return 1
    fi
    note "Downloading $archive ($tag)..."
    if ! curl --fail --silent --show-error --location \
        "$base/$archive" --output "$download_dir/$archive"; then
        rm -rf "$download_dir"
        return 1
    fi
    actual=$(sha256_of "$download_dir/$archive")
    if [ "$actual" != "$expected" ]; then
        rm -rf "$download_dir"
        die "checksum verification failed for $archive"
    fi
    note "SHA-256 verified: $actual"
    mkdir "$download_dir/extract"
    tar -xzf "$download_dir/$archive" -C "$download_dir/extract"
    [ -f "$download_dir/extract/rrsreadline" ] || { rm -rf "$download_dir"; die "$archive does not contain rrsreadline"; }
    mkdir -p "$release_dir"
    cp "$download_dir/extract/rrsreadline" "$release_dir/rrsreadline.tmp"
    chmod 0755 "$release_dir/rrsreadline.tmp"
    mv -f "$release_dir/rrsreadline.tmp" "$release_dir/rrsreadline"
    rm -rf "$download_dir"
}

# Builds tag $1 from source in a temporary git worktree.
build_tag() {
    tag=$1
    command -v git >/dev/null 2>&1 || die 'git is required to build a tag from source'
    command -v cargo >/dev/null 2>&1 || die 'cargo is required to build a tag from source'
    if ! git -C "$root_dir" rev-parse --verify --quiet "refs/tags/$tag" >/dev/null; then
        note "Fetching tag $tag..."
        git -C "$root_dir" fetch --quiet origin "refs/tags/$tag:refs/tags/$tag" ||
            die "tag $tag was not found"
    fi
    worktree_parent=$(mktemp -d "${TMPDIR:-/tmp}/rrsreadline-tag.XXXXXX")
    worktree="$worktree_parent/src"
    note "Building $tag from source in a temporary git worktree..."
    git -C "$root_dir" worktree add --quiet --detach "$worktree" "$tag" >&2
    status=0
    (cd "$worktree" && CARGO_TARGET_DIR="$cache_root/build-target" cargo build --release --locked) >&2 ||
        status=$?
    if [ "$status" -eq 0 ]; then
        mkdir -p "$release_dir"
        cp "$cache_root/build-target/release/rrsreadline" "$release_dir/rrsreadline.tmp"
        chmod 0755 "$release_dir/rrsreadline.tmp"
        mv -f "$release_dir/rrsreadline.tmp" "$release_dir/rrsreadline"
    fi
    git -C "$root_dir" worktree remove --force "$worktree" >/dev/null 2>&1 || true
    rm -rf "$worktree_parent"
    [ "$status" -eq 0 ] || die "building $tag failed"
}

resolve_release() {
    tag=$1
    release_dir="$cache_root/$tag/$(uname -s)-$(uname -m)"
    if [ ! -x "$release_dir/rrsreadline" ]; then
        if [ "${RRSREADLINE_TRY_FROM_SOURCE:-0}" = 1 ] || ! download_release "$tag"; then
            [ "${RRSREADLINE_TRY_FROM_SOURCE:-0}" = 1 ] || note "Could not download $tag; building it from source instead."
            build_tag "$tag"
        fi
    fi
    binary="$release_dir/rrsreadline"
    binary_label="release $tag"
}

resolve_binary() {
    case "$version" in
        ''|main|current|checkout|HEAD) build_checkout ;;
        v[0-9]*) resolve_release "$version" ;;
        *)
            [ -f "$version" ] && [ -x "$version" ] || die "not an executable file: $version"
            binary=$(CDPATH='' cd -- "$(dirname -- "$version")" && pwd -P)/$(basename -- "$version")
            binary_label="$binary"
            ;;
    esac
    binary_version=$("$binary" --version 2>/dev/null || echo 'rrsreadline (unknown version)')
}

# ---------------------------------------------------------------------------
# --install / --restore
# ---------------------------------------------------------------------------

confirm() {
    [ "$assume_yes" -eq 1 ] && return 0
    printf '%s [y/N] ' "$1" >&2
    answer=
    if ! { read -r answer </dev/tty; } 2>/dev/null; then
        note 'No terminal to ask for confirmation; re-run with --yes.'
        return 1
    fi
    case "$answer" in
        y|Y|yes|YES|s|S|si|sí|SI) return 0 ;;
        *) return 1 ;;
    esac
}

install_binary() {
    resolve_binary
    destination="$install_dir/rrsreadline"
    backup=
    if [ -e "$destination" ]; then
        current=$("$destination" --version 2>/dev/null | awk '{print $2}' || true)
        backup="$destination.bak-${current:-unknown}-$(date +%Y%m%d-%H%M%S)"
    fi
    note "Binary to install: $binary ($binary_version, $binary_label)"
    note "Destination:       $destination"
    [ -n "$backup" ] && note "Backup of current:  $backup"
    confirm "Replace $destination?" || die 'cancelled; nothing was changed'
    mkdir -p "$install_dir"
    if [ -n "$backup" ]; then
        cp -p "$destination" "$backup"
    fi
    staged=$(mktemp "$install_dir/.rrsreadline.XXXXXX")
    cp "$binary" "$staged"
    chmod 0755 "$staged"
    # A rename gives the new binary a new inode, which macOS code signing
    # requires when a running binary is replaced.
    mv -f "$staged" "$destination"
    note "Installed $binary_version to $destination."
    # shellcheck disable=SC2016 # the backticks are literal
    note 'Your shell startup files were not changed. Open a new terminal (or run `exec zsh`) to load it.'
    if [ -n "$backup" ]; then
        note 'To go back to the previous binary, run either:'
        note "  $script_dir/try.sh --restore"
        note "  mv $(quote "$backup") $(quote "$destination")"
    fi
}

restore_binary() {
    destination="$install_dir/rrsreadline"
    # Backup names end in a sortable timestamp; the newest is restored.
    latest=$(find "$install_dir" -maxdepth 1 -name 'rrsreadline.bak-*' -type f 2>/dev/null |
        awk -F'-' '{ print $NF "\t" $0 }' | sort | tail -n 1 | cut -f 2-)
    [ -n "$latest" ] || die "no backup (rrsreadline.bak-*) found in $install_dir"
    restored_version=$("$latest" --version 2>/dev/null || echo unknown)
    note "Backup to restore: $latest ($restored_version)"
    note "Destination:       $destination"
    confirm "Restore it?" || die 'cancelled; nothing was changed'
    mv -f "$latest" "$destination"
    note "Restored $restored_version to $destination. Open a new terminal to use it."
}

case "$action" in
    print-binary)
        resolve_binary
        printf '%s\n' "$binary"
        exit 0
        ;;
    install)
        install_binary
        exit 0
        ;;
    restore)
        restore_binary
        exit 0
        ;;
esac

# ---------------------------------------------------------------------------
# The sandbox
# ---------------------------------------------------------------------------

resolve_binary

tmp_base=${TMPDIR:-/tmp}
sandbox=$(mktemp -d "${tmp_base%/}/rrsreadline-try.XXXXXX")
sandbox=$(CDPATH='' cd -- "$sandbox" && pwd -P)

real_history=
history_fingerprint=

fingerprint() {
    if [ -f "$1" ]; then
        # Size, modification time and content hash.
        # shellcheck disable=SC2012 # only for this one known path
        printf '%s %s\n' "$(ls -ln "$1" | awk '{print $5, $6, $7, $8}')" "$(sha256_of "$1")"
    else
        echo missing
    fi
}

cleanup() {
    status=$?
    trap - EXIT
    if [ -n "$real_history" ] && [ "$(fingerprint "$real_history")" != "$history_fingerprint" ]; then
        note "Warning: $real_history changed while the sandbox was running."
        note 'The sandbox only writes to its own copy; another shell may have written it.'
        [ -n "$try_command" ] && status=3
    fi
    if [ "$keep_sandbox" -eq 1 ]; then
        note "Sandbox kept in $sandbox"
    else
        case "$sandbox" in
            */rrsreadline-try.*) rm -rf "$sandbox" ;;
        esac
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 143' TERM
# Ctrl-C belongs to the sandboxed shell. A handler (unlike an ignored
# signal) is reset for the child, so the shell keeps its own Ctrl-C.
trap ':' INT

mkdir -p "$sandbox/bin" "$sandbox/libexec" "$sandbox/home/.config/rrsreadline"
cp "$binary" "$sandbox/libexec/rrsreadline"
chmod 0755 "$sandbox/libexec/rrsreadline"

# Every call goes through a wrapper with HOME inside the sandbox, so versions
# that ignore $HISTFILE (v0.1.6 reads ~/.zsh_history) see the sandbox history
# and a copy of the configuration.
cat >"$sandbox/bin/rrsreadline" <<EOF
#!/bin/sh
# rrsreadline try sandbox: run the binary with HOME inside the sandbox.
HOME=$(quote "$sandbox/home")
export HOME
unset XDG_CONFIG_HOME
exec $(quote "$sandbox/libexec/rrsreadline") "\$@"
EOF
chmod 0755 "$sandbox/bin/rrsreadline"

user_config="${XDG_CONFIG_HOME:-$home_dir/.config}/rrsreadline/config.toml"
[ -f "$user_config" ] || user_config="$home_dir/.config/rrsreadline/config.toml"
if [ -f "$user_config" ]; then
    cp "$user_config" "$sandbox/home/.config/rrsreadline/config.toml"
fi

# Copies a startup file without its rrsreadline integration: the marked
# block is dropped and any other `rrsreadline ... init <shell>` line becomes
# a no-op, so the user's prompt and plugins still load.
strip_rc() {
    sed -E \
        -e '/# >>> rrsreadline initialize >>>/,/# <<< rrsreadline initialize <<</d' \
        -e '/rrsreadline[^#]*[[:space:]]init[[:space:]]+(zsh|bash|fish)/s/^([[:space:]]*)(.*)$/\1true # [rrsreadline try] \2/' \
        "$1" >"$2"
}

# The demo history, one entry per line, oldest first. `\n` inside an entry
# separates the lines of a multi-line command.
demo_entries() {
    cat <<'EOF'
git status
git log --oneline --graph --decorate -20
git commit -m "fix: tidy up the list rendering"
cargo build --release
cargo test --all-targets --locked -- --test-threads=1
cargo clippy --all-targets --all-features -- -D warnings
docker ps -a
docker compose up -d --build
docker run --rm -it -v "$PWD:/work" -w /work -e RUST_BACKTRACE=1 -e CARGO_TERM_COLOR=always rust:1.88 cargo test --all-targets --locked -- --test-threads=1 --nocapture
echo niño café
echo 漢字テスト
for i in 1 2 3\ndo\n  echo "$i"\ndone
git status
git push origin HEAD
cargo build --release
ls -la
EOF
}

write_demo_history() {
    destination=$1
    case "$shell_name" in
        zsh)
            # Let Zsh write the file, so non-ASCII text is metafied and the
            # multi-line loop uses Zsh's continuation lines.
            script="$sandbox/demo-history.zsh"
            {
                printf 'fc -p %s 1000 1000\n' "$(quote "$destination")"
                # $'...' turns the `\n` separators into newlines.
                demo_entries | sed "s/'/\\\\'/g" | while IFS= read -r entry; do
                    printf "print -sr -- \$'%s'\n" "$entry"
                done
                printf 'fc -W %s\n' "$(quote "$destination")"
            } >"$script"
            HISTFILE='' SAVEHIST=0 zsh -f -i -c ". $(quote "$script")" </dev/null >/dev/null 2>&1 ||
                die 'could not write the demo Zsh history'
            ;;
        bash)
            # Timestamped, as Bash writes it with HISTTIMEFORMAT and
            # `shopt -s cmdhist lithist`: an entry spans every line up to the
            # next `#<seconds>` line, so the loop stays one multi-line entry.
            demo_entries | awk '
                { gsub(/\\n/, "\n"); printf "#%d\n%s\n", 1700000000 + NR, $0 }
            ' >"$destination"
            ;;
        fish)
            # Fish's own format, which keeps `\n` escapes for multi-line
            # commands; the loop is rewritten in fish syntax.
            demo_entries | sed -e 's/\\ndo\\n  /\\n    /' -e 's/\\ndone$/\\nend/' | awk '
                { printf "- cmd: %s\n  when: %d\n", $0, 1700000000 + NR }
            ' >"$destination"
            ;;
    esac
    chmod 0600 "$destination"
}

prepare_history() {
    real=$1
    destination=$2
    mkdir -p "$(dirname -- "$destination")"
    if [ "$history_mode" = mine ]; then
        if [ -f "$real" ] && [ -r "$real" ]; then
            real_history=$real
            history_fingerprint=$(fingerprint "$real")
            cp "$real" "$destination"
            chmod 0600 "$destination"
            history_source="copia de $real"
            return
        fi
        note "No readable history at $real; using the demo history instead."
        history_mode=demo
    fi
    write_demo_history "$destination"
    history_source='historial de demostración'
}

write_banner() {
    cat >"$sandbox/banner.txt" <<EOF

  ┌─ rrsreadline · entorno de prueba ($shell_name) ────────────────────
  │ Binario:   $binary_version ($binary_label)
  │ Historial: $history_source
  │            (tu historial real no se modifica)
  │
  │ Escribe el inicio de un comando para ver sugerencias.
  │   ↑/↓        recorrer la lista
  │   Enter/Tab  aceptar la sugerencia resaltada (no la ejecuta)
  │   editar     la lista vuelve con el texto nuevo
  │   Enter      ejecutar; la lista desaparece antes de la salida
  │   Esc        ocultar la lista$( [ "$shell_name" = zsh ] && printf '   ·   F2  mostrar/ocultar')
  │
  │ Salir: exit o Ctrl-D. Se borra todo el entorno de prueba.
  └──────────────────────────────────────────────────────────────────

EOF
}

generate_init() {
    # The generated script names the binary it came from (the copy in
    # libexec); point it at the wrapper instead.
    if ! "$sandbox/bin/rrsreadline" init "$1" >"$sandbox/init.raw" 2>"$sandbox/init.err"; then
        return 1
    fi
    sed "s|$sandbox/libexec/rrsreadline|$sandbox/bin/rrsreadline|g" "$sandbox/init.raw" >"$2"
    if ! grep -F "$sandbox/bin/rrsreadline" "$2" >/dev/null 2>&1; then
        note "Note: the $1 integration does not name the wrapper; the binary may read your real \$HOME (read-only)."
    fi
}

export RRSREADLINE_TRY_SANDBOX="$sandbox"
if [ -n "$try_command" ]; then
    export RRSREADLINE_TRY_QUIET=1
fi

run_shell() {
    status=0
    "$@" || status=$?
    return "$status"
}

case "$shell_name" in
    zsh)
        command -v zsh >/dev/null 2>&1 || die 'zsh is not installed'
        user_zdotdir=${ZDOTDIR:-$home_dir}
        prepare_history "${RRSREADLINE_TRY_HISTFILE:-$user_zdotdir/.zsh_history}" "$sandbox/home/.zsh_history"
        generate_init zsh "$sandbox/init.zsh" || die "$(cat "$sandbox/init.err")"
        mkdir -p "$sandbox/zdotdir"
        [ -f "$user_zdotdir/.zshrc" ] && strip_rc "$user_zdotdir/.zshrc" "$sandbox/user.zshrc"
        cat >"$sandbox/zdotdir/.zshenv" <<EOF
# rrsreadline try sandbox: load the user's .zshenv but keep this ZDOTDIR.
if [[ -r $(quote "$user_zdotdir/.zshenv") ]]; then
    source $(quote "$user_zdotdir/.zshenv")
fi
ZDOTDIR=$(quote "$sandbox/zdotdir")
EOF
        cat >"$sandbox/zdotdir/.zshrc" <<'EOF'
# rrsreadline try sandbox: the user's .zshrc without its rrsreadline block,
# a copy of the history and the integration of the binary being tried.
if [[ -r "$RRSREADLINE_TRY_SANDBOX/user.zshrc" ]]; then
    source "$RRSREADLINE_TRY_SANDBOX/user.zshrc"
fi
HISTFILE="$RRSREADLINE_TRY_SANDBOX/home/.zsh_history"
export PATH="$RRSREADLINE_TRY_SANDBOX/bin:$PATH"
source "$RRSREADLINE_TRY_SANDBOX/init.zsh"
[[ -n ${RRSREADLINE_TRY_QUIET-} ]] || cat "$RRSREADLINE_TRY_SANDBOX/banner.txt"
EOF
        write_banner
        if [ -n "$try_command" ]; then
            run_shell env ZDOTDIR="$sandbox/zdotdir" zsh -i -c "$try_command"
        else
            run_shell env ZDOTDIR="$sandbox/zdotdir" zsh -i
        fi
        ;;
    bash)
        bash_bin=${RRSREADLINE_TRY_BASH:-}
        if [ -z "$bash_bin" ]; then
            brew_prefix=$(brew --prefix 2>/dev/null || true)
            for candidate in "$(command -v bash 2>/dev/null || true)" \
                ${brew_prefix:+"$brew_prefix/bin/bash"} /opt/homebrew/bin/bash /usr/local/bin/bash; do
                [ -n "$candidate" ] && [ -x "$candidate" ] || continue
                if "$candidate" -c '(( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) ))' 2>/dev/null; then
                    bash_bin=$candidate
                    break
                fi
            done
        fi
        [ -n "$bash_bin" ] || die 'Bash 4.4 or newer is required (on macOS: brew install bash)'
        prepare_history "${RRSREADLINE_TRY_HISTFILE:-$home_dir/.bash_history}" "$sandbox/home/.bash_history"
        if [ "$history_mode" = demo ]; then
            export RRSREADLINE_TRY_DEMO=1
        fi
        generate_init bash "$sandbox/init.bash" || die "$(cat "$sandbox/init.err")"
        if [ -f "$home_dir/.bashrc" ]; then
            strip_rc "$home_dir/.bashrc" "$sandbox/user.bashrc"
        fi
        if [ "$(uname -s)" = Darwin ] && [ -f "$home_dir/.bash_profile" ]; then
            # macOS terminals start login shells; the profile usually sources
            # ~/.bashrc, which is redirected to the stripped copy.
            strip_rc "$home_dir/.bash_profile" "$sandbox/user.bash_profile.tmp"
            # shellcheck disable=SC2016 # the variable is expanded by Bash later
            sed -e 's|~/\.bashrc|${RRSREADLINE_TRY_SANDBOX}/user.bashrc|g' \
                -e 's|\$HOME/\.bashrc|${RRSREADLINE_TRY_SANDBOX}/user.bashrc|g' \
                -e 's|\${HOME}/\.bashrc|${RRSREADLINE_TRY_SANDBOX}/user.bashrc|g' \
                "$sandbox/user.bash_profile.tmp" >"$sandbox/user.bash_profile"
        fi
        cat >"$sandbox/bashrc" <<'EOF'
# rrsreadline try sandbox: the user's startup file without its rrsreadline
# block, a copy of the history and the integration of the binary being tried.
if [ -r "$RRSREADLINE_TRY_SANDBOX/user.bash_profile" ]; then
    . "$RRSREADLINE_TRY_SANDBOX/user.bash_profile"
elif [ -r "$RRSREADLINE_TRY_SANDBOX/user.bashrc" ]; then
    . "$RRSREADLINE_TRY_SANDBOX/user.bashrc"
fi
HISTFILE="$RRSREADLINE_TRY_SANDBOX/home/.bash_history"
if [ -n "${RRSREADLINE_TRY_DEMO-}" ]; then
    # The demo history is timestamped and keeps multi-line commands whole;
    # read (and write) it like that.
    shopt -s cmdhist lithist
    HISTTIMEFORMAT=${HISTTIMEFORMAT:-'%F %T  '}
fi
export PATH="$RRSREADLINE_TRY_SANDBOX/bin:$PATH"
. "$RRSREADLINE_TRY_SANDBOX/init.bash"
[ -n "${RRSREADLINE_TRY_QUIET-}" ] || cat "$RRSREADLINE_TRY_SANDBOX/banner.txt"
EOF
        write_banner
        if [ -n "$try_command" ]; then
            run_shell "$bash_bin" --rcfile "$sandbox/bashrc" -i -c "$try_command"
        else
            run_shell "$bash_bin" --rcfile "$sandbox/bashrc" -i
        fi
        ;;
    fish)
        if ! command -v fish >/dev/null 2>&1; then
            die 'fish is not installed. Install it (for example: brew install fish) and try again.'
        fi
        if ! "$sandbox/bin/rrsreadline" init fish >/dev/null 2>&1; then
            die "$binary_version has no Fish integration yet (\`rrsreadline init fish\` failed)."
        fi
        user_fish_dir="${XDG_CONFIG_HOME:-$home_dir/.config}/fish"
        user_fish_data="${XDG_DATA_HOME:-$home_dir/.local/share}/fish"
        mkdir -p "$sandbox/config/fish" "$sandbox/data/fish"
        prepare_history "${RRSREADLINE_TRY_HISTFILE:-$user_fish_data/fish_history}" "$sandbox/data/fish/fish_history"
        generate_init fish "$sandbox/init.fish" || die "$(cat "$sandbox/init.err")"
        [ -f "$user_fish_dir/config.fish" ] && strip_rc "$user_fish_dir/config.fish" "$sandbox/user.config.fish"
        [ -f "$user_fish_dir/fish_variables" ] && cp "$user_fish_dir/fish_variables" "$sandbox/config/fish/fish_variables"
        cat >"$sandbox/config/fish/config.fish" <<EOF
# rrsreadline try sandbox: the user's functions, conf.d snippets (except
# rrsreadline's) and config.fish without its rrsreadline block.
set -l user_fish_dir $(quote "$user_fish_dir")
if test -d \$user_fish_dir/functions
    set -p fish_function_path \$user_fish_dir/functions
end
if test -d \$user_fish_dir/completions
    set -p fish_complete_path \$user_fish_dir/completions
end
for snippet in \$user_fish_dir/conf.d/*.fish
    string match -q '*rrsreadline*' -- \$snippet; or source \$snippet
end
if test -r "\$RRSREADLINE_TRY_SANDBOX/user.config.fish"
    source "\$RRSREADLINE_TRY_SANDBOX/user.config.fish"
end
fish_add_path --prepend --path "\$RRSREADLINE_TRY_SANDBOX/bin"
source "\$RRSREADLINE_TRY_SANDBOX/init.fish"
if not set -q RRSREADLINE_TRY_QUIET
    cat "\$RRSREADLINE_TRY_SANDBOX/banner.txt"
end
EOF
        write_banner
        if [ -n "$try_command" ]; then
            run_shell env XDG_CONFIG_HOME="$sandbox/config" XDG_DATA_HOME="$sandbox/data" fish -i -c "$try_command"
        else
            run_shell env XDG_CONFIG_HOME="$sandbox/config" XDG_DATA_HOME="$sandbox/data" fish -i
        fi
        ;;
esac
