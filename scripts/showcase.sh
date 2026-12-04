#!/bin/sh
# Generates the before/after showcase (target/showcase/index.html).
#
#   scripts/showcase.sh                    # v0.1.6 vs this checkout
#   scripts/showcase.sh --open             # ... and open the report
#   scripts/showcase.sh --before ./old-rrsreadline --after ./new-rrsreadline
#   scripts/showcase.sh --only zsh-ctrl-c,bash-abajo

set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
root_dir=$(dirname -- "$script_dir")
before=v0.1.6
after=
out="$root_dir/target/showcase"
open_report=0
only=
strict=

usage() {
    cat <<'EOF'
Usage: scripts/showcase.sh [--before vX.Y.Z|PATH] [--after PATH] [--out DIR]
                           [--only ID[,ID...]] [--strict] [--open]

Runs every scenario of examples/showcase/scenarios.rs with two rrsreadline
binaries in real shells and writes a side-by-side report:
  DIR/index.html   self-contained page (default DIR: target/showcase)
  DIR/report.md    summary table
  DIR/screens.txt  every captured screen as text

  --before   A release tag (default v0.1.6: downloaded with SHA-256
             verification and cached, or built from the tag) or a binary.
  --after    A binary (default: build this checkout in release mode).
  --only     Run only these scenario ids (see `--list`).
  --list     List the scenarios and exit.
  --strict   Exit with status 1 unless every scenario shows its improvement.
  --open     Open index.html (macOS `open`, Linux `xdg-open`).

Bash scenarios need Bash 4.4+; on macOS the Homebrew Bash is used
automatically (or set RRSREADLINE_SHOWCASE_BASH). Fish scenarios need
fish 4.0+ (or set RRSREADLINE_SHOWCASE_FISH); without it they are marked
as skipped.
EOF
}

die() {
    printf 'showcase.sh: %s\n' "$*" >&2
    exit 1
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --before) [ "$#" -ge 2 ] || die '--before requires a tag or a path'; before=$2; shift 2 ;;
        --before=*) before=${1#*=}; shift ;;
        --after) [ "$#" -ge 2 ] || die '--after requires a path'; after=$2; shift 2 ;;
        --after=*) after=${1#*=}; shift ;;
        --out) [ "$#" -ge 2 ] || die '--out requires a directory'; out=$2; shift 2 ;;
        --out=*) out=${1#*=}; shift ;;
        --only) [ "$#" -ge 2 ] || die '--only requires scenario ids'; only=$2; shift 2 ;;
        --only=*) only=${1#*=}; shift ;;
        --strict) strict=--strict; shift ;;
        --open) open_report=1; shift ;;
        --list)
            cd "$root_dir"
            exec cargo run --quiet --release --locked --example showcase -- --list
            ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'showcase.sh: unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done

command -v cargo >/dev/null 2>&1 || die 'cargo is required'

# try.sh resolves tags (download + checksum, or build from source) and
# builds the checkout; it prints the binary path.
before_bin=$("$script_dir/try.sh" --print-binary --version "$before")
case "$before" in
    v[0-9]*) before_label=$before ;;
    *) before_label="$("$before_bin" --version 2>/dev/null || echo rrsreadline) ($(basename -- "$before"))" ;;
esac

if [ -n "$after" ]; then
    after_bin=$("$script_dir/try.sh" --print-binary --version "$after")
    after_label="$("$after_bin" --version 2>/dev/null || echo rrsreadline) ($(basename -- "$after"))"
else
    after_bin=$("$script_dir/try.sh" --print-binary --version main)
    describe=$(git -C "$root_dir" describe --tags --always --dirty 2>/dev/null || true)
    branch=$(git -C "$root_dir" rev-parse --abbrev-ref HEAD 2>/dev/null || true)
    after_label="${branch:-checkout}${describe:+ ($describe)}"
fi

cd "$root_dir"
set -- --before "$before_bin" --after "$after_bin" --out "$out" \
    --before-label "$before_label" --after-label "$after_label"
[ -n "$only" ] && set -- "$@" --only "$only"
[ -n "$strict" ] && set -- "$@" "$strict"
status=0
report=$(cargo run --quiet --release --locked --example showcase -- "$@") || status=$?
[ -n "$report" ] || exit "$status"

printf 'Report: %s\n' "$report"
if [ "$open_report" -eq 1 ]; then
    if command -v open >/dev/null 2>&1 && [ "$(uname -s)" = Darwin ]; then
        open "$report"
    elif command -v xdg-open >/dev/null 2>&1; then
        xdg-open "$report" >/dev/null 2>&1 &
    else
        printf 'Open it in a browser: file://%s\n' "$report"
    fi
fi
exit "$status"
