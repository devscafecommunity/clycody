#!/bin/sh
# clycody installer and updater.
#
#   curl -fsSL https://raw.githubusercontent.com/devscafecommunity/clycody/main/scripts/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --update
#
# Builds clycody from source (there are no prebuilt binaries yet) and puts the
# binary in ~/.local/bin, plus a `cly` symlink. Running it again updates to the
# latest `main`.
# POSIX sh; needs git, a Rust toolchain (cargo) and a C compiler.

set -eu

REPO_URL="${CLYCODY_REPO:-https://github.com/devscafecommunity/clycody.git}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/clycody"
SRC_DIR="$DATA_DIR/src"
STAMP="$DATA_DIR/installed-commit"
PREFIX="${CLYCODY_PREFIX:-$HOME/.local}"
REF="main"
ACTION="install"
FORCE=0

usage() {
    cat <<'EOF'
clycody installer

Usage: install.sh [options]

  (no option)     Install, or update if already installed
  --update        Update to the latest commit of the chosen ref
  --ref REF       Branch, tag or commit to build (default: main)
  --prefix DIR    Install into DIR/bin (default: ~/.local, or $CLYCODY_PREFIX)
  --force         Rebuild even if already up to date
  --uninstall     Remove the binary, the `cly` alias and the cached sources
  --check         Only report whether an update is available
  -h, --help      Show this help

Environment: CLYCODY_REPO (git URL), CLYCODY_PREFIX, XDG_DATA_HOME.
EOF
}

say() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mwarning:\033[0m %s\n' "$*" >&2; }
die() {
    printf '\033[1;31merror:\033[0m %s\n' "$*" >&2
    exit 1
}
need() { command -v "$1" >/dev/null 2>&1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --update) ACTION="install" ;;
        --ref)
            [ $# -ge 2 ] || die "--ref needs a value"
            REF="$2"
            shift
            ;;
        --ref=*) REF="${1#--ref=}" ;;
        --prefix)
            [ $# -ge 2 ] || die "--prefix needs a value"
            PREFIX="$2"
            shift
            ;;
        --prefix=*) PREFIX="${1#--prefix=}" ;;
        --force) FORCE=1 ;;
        --uninstall) ACTION="uninstall" ;;
        --check) ACTION="check" ;;
        -h | --help)
            usage
            exit 0
            ;;
        *) die "unknown option: $1 (see --help)" ;;
    esac
    shift
done

BIN_DIR="$PREFIX/bin"
BIN="$BIN_DIR/clycody"
# Short alias, a symlink to the binary.
ALIAS="$BIN_DIR/cly"

# Whether $ALIAS is our symlink.
alias_is_ours() {
    [ -L "$ALIAS" ] && [ "$(readlink "$ALIAS")" = "clycody" ]
}

uninstall() {
    removed=0
    if alias_is_ours; then
        rm -f "$ALIAS"
        say "Removed $ALIAS"
        removed=1
    fi
    if [ -e "$BIN" ]; then
        rm -f "$BIN"
        say "Removed $BIN"
        removed=1
    fi
    if [ -d "$DATA_DIR" ]; then
        rm -rf "$DATA_DIR"
        say "Removed $DATA_DIR"
        removed=1
    fi
    [ "$removed" = 1 ] || say "Nothing to remove"
    say "Settings in ${XDG_CONFIG_HOME:-$HOME/.config}/clycody were kept"
}

check_tools() {
    need git || die "git is required"
    if ! need cargo; then
        die "cargo is required. Install Rust with:
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
then open a new shell and run this script again."
    fi
    # tree-sitter grammars are C code compiled by build scripts.
    if ! need cc && ! need gcc && ! need clang; then
        die "a C compiler is required (install build-essential, gcc or clang)"
    fi
}

# Clone or refresh the sources and check out $REF; prints the commit.
fetch_sources() {
    mkdir -p "$DATA_DIR"
    if [ -d "$SRC_DIR/.git" ]; then
        git -C "$SRC_DIR" remote set-url origin "$REPO_URL"
        git -C "$SRC_DIR" fetch --quiet --tags origin
    else
        rm -rf "$SRC_DIR"
        git clone --quiet "$REPO_URL" "$SRC_DIR"
    fi
    # A branch name follows its remote head; tags and commits are used as is.
    if git -C "$SRC_DIR" rev-parse --verify --quiet "origin/$REF^{commit}" >/dev/null; then
        target="origin/$REF"
    elif git -C "$SRC_DIR" rev-parse --verify --quiet "$REF^{commit}" >/dev/null; then
        target="$REF"
    else
        die "unknown ref: $REF"
    fi
    git -C "$SRC_DIR" -c advice.detachedHead=false checkout --quiet --force "$target"
    git -C "$SRC_DIR" clean -fdq
    git -C "$SRC_DIR" rev-parse HEAD
}

installed_commit() {
    if [ -f "$STAMP" ] && [ -x "$BIN" ]; then
        cat "$STAMP"
    fi
}

check_update() {
    need git || die "git is required"
    current="$(installed_commit)"
    [ -n "$current" ] || {
        say "clycody is not installed (by this script) in $BIN_DIR"
        return 0
    }
    latest="$(git ls-remote "$REPO_URL" "refs/heads/$REF" "refs/tags/$REF" | head -n 1 | cut -f1)"
    [ -n "$latest" ] || die "could not resolve $REF on $REPO_URL"
    if [ "$current" = "$latest" ]; then
        say "Up to date ($(printf '%.8s' "$current"))"
    else
        say "Update available: $(printf '%.8s' "$current") -> $(printf '%.8s' "$latest") (run with --update)"
    fi
}

install() {
    check_tools
    previous="$(installed_commit)"
    say "Fetching $REPO_URL ($REF)"
    commit="$(fetch_sources)"
    short="$(printf '%.8s' "$commit")"
    if [ "$previous" = "$commit" ] && [ "$FORCE" = 0 ]; then
        say "clycody is already up to date ($short): $BIN"
        return 0
    fi
    if [ -n "$previous" ]; then
        if git -C "$SRC_DIR" merge-base --is-ancestor "$previous" "$commit" 2>/dev/null; then
            say "Updating $(printf '%.8s' "$previous") -> $short"
            git -C "$SRC_DIR" log --oneline --no-decorate "$previous..$commit" | head -n 20 | sed 's/^/    /'
        else
            say "Switching $(printf '%.8s' "$previous") -> $short"
        fi
    fi
    say "Building (release; the first build takes a few minutes)"
    # rust-toolchain.toml in the sources selects the toolchain via rustup.
    (cd "$SRC_DIR" && cargo build --release --locked -p clycody-cli)
    mkdir -p "$BIN_DIR"
    # Copy then rename, so a running clycody is never half-overwritten.
    cp "$SRC_DIR/target/release/clycody" "$BIN.new"
    chmod 755 "$BIN.new"
    mv -f "$BIN.new" "$BIN"
    printf '%s\n' "$commit" >"$STAMP"
    say "Installed $("$BIN" --version) ($short) to $BIN"
    if alias_is_ours || { [ ! -e "$ALIAS" ] && [ ! -L "$ALIAS" ]; }; then
        ln -sfn clycody "$ALIAS"
        say "Short command: cly"
    else
        warn "$ALIAS already exists and is not clycody's; the short command 'cly' was not installed"
    fi
    case ":$PATH:" in
        *":$BIN_DIR:"*) ;;
        *) warn "$BIN_DIR is not in your PATH. Add this to your shell profile:
    export PATH=\"$BIN_DIR:\$PATH\"" ;;
    esac
    if [ -f "$SRC_DIR/scripts/install.sh" ]; then
        say "Update later with: sh $SRC_DIR/scripts/install.sh --update"
    else
        say "Update later with: curl -fsSL https://raw.githubusercontent.com/devscafecommunity/clycody/main/scripts/install.sh | sh -s -- --update"
    fi
}

case "$ACTION" in
    install) install ;;
    uninstall) uninstall ;;
    check) check_update ;;
esac
