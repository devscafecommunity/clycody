# Development guide

How to work on clycody, so any machine or contributor (human or agent) can pick up where the last
one stopped. Start with [roadmap.md](roadmap.md) to choose the next item; the design lives in the
other files of `docs/`.

## Setup

- Rust stable (pinned by `rust-toolchain.toml`; edition 2024, MSRV 1.85).
- Optional, for LSP work: `rustup component add rust-analyzer` (install it for your *default*
  toolchain too, otherwise the rustup proxy fails when clycody runs outside cargo).
- Optional, for the PTY smoke test: Python 3 + `pip install pyte`.

```sh
cargo run -p clycody-cli -- .          # run on the current folder
cargo run -p clycody-cli -- src/x.rs   # open a file
```

## Workflow

1. Branch `feature/<topic>` from an up-to-date `main`. `main` is the only long-lived branch.
2. Open the PR **against `main`** (`gh pr create --base main`), even if it depends on an unmerged
   PR. Never stack bases: a PR merged into another feature branch does not reach `main`.
3. One roadmap item per PR. In the same PR, update `docs/roadmap.md` checkboxes and the README keys
   table when behaviour changes.
4. The PR body lists what was verified: test counts, the PTY run, and any bugs found along the way.
5. Pushes that touch `.github/workflows/` need a token with `workflow` scope (or SSH).

## Quality gate (exactly what CI runs)

```sh
cargo fmt --all --check \
  && RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets \
  && RUSTFLAGS="-D warnings" cargo test --workspace
```

Extra checks, not in CI:

```sh
cargo test -p clycody-lsp --test rust_analyzer -- --ignored   # real rust-analyzer
python3 scripts/pty_smoke.py            # real binary in a PTY (CLYCODY_BIN overrides the path)
python3 scripts/pty_smoke.py kitty      # same, with kitty keyboard detection enabled
```

## Architecture rules

See [architecture.md](architecture.md). In practice:

| Crate | Rule |
|---|---|
| `clycody-core` | pure (ropey only). Positions are **char indices**; CRLF is normalized to LF in memory and restored on save. |
| `clycody-syntax` | tree-sitter only; each grammar is a `lang-*` feature. |
| `clycody-layout` | no terminal I/O: geometry, hit-map, keymap, palette model. |
| `clycody-lsp` | own types (no `lsp-types`), owns its tokio runtime; tests use the in-process fake server in `client.rs`. |
| `clycody-config` | no terminal and no threads: `Watcher::poll` is driven by `ui_loop.rs`. A new setting needs a field in `schema.rs`, its effective value in `lib.rs` and a line in `config.md`. |
| `clycody-tui` | the only crate touching ratatui/crossterm. `App` (in `app.rs`) has **no terminal or runtime access**: it queues `IoRequest`s in `io_out` and receives `LspEvent`s via `handle_lsp`; only `ui_loop.rs` owns the `LspManager`. |
| `clycody-cli` | composition root (arg parsing, wiring). |

## Testing UI behaviour

End-to-end tests live in `crates/clycody-tui/src/app_tests.rs`:

1. Drive `App::handle(InputEvent)`.
2. Call `App::prepare(Rect)`.
3. Render into ratatui's `TestBackend` and assert on the screen strings or cell styles.

Index screen strings by **chars**, not bytes: box-drawing glyphs are multi-byte.

The PTY smoke test catches terminal-protocol bugs that `TestBackend` cannot see. For example, it
found that ratatui's `Terminal::clear()` aborted startup on terminals that ignore cursor-position
queries.

## Pitfalls

- **Doc comments:** `missing_docs = warn` with `-D warnings` in CI, so every `pub` item (variants and fields included) needs a doc comment.
- **Unused dependencies:** newer cargo warns on unused workspace or crate dependencies. Add a dependency in the PR that uses it; wired-but-empty crates use `use other_crate as _;`.
- **`Terminal::clear()`:** never call ratatui's version. Clear with `crossterm::terminal::Clear(ClearType::All)` in the terminal guard.
- **Ctrl+\\:** legacy terminals send it as 0x1c, which crossterm reports as Ctrl+4. It is normalized in `input.rs`.
- **Ctrl+Shift+letter:** only distinguishable with the kitty keyboard protocol. Always provide a fallback. `CLYCODY_NO_KITTY_KEYS=1` skips the detection.
- **crossterm version:** use 0.29 with ratatui 0.30; check with `cargo tree -d`.
- **tree-sitter invalidation:** when you drop a tree-sitter tree (undo/redo), also reset `DocSyntax::parsed`, or highlighting vanishes after a no-op undo.
- **Formatting:** `cargo fmt` reflows code, so re-check edits made by text replacement after formatting.
- **Slow CI queues:** CI can sit queued on GitHub runners for a long time; that is not a failure.

## Adding a language

1. A row in `clycody-syntax/src/lang.rs` (`languages!`): name, LSP id, fence names, extensions, files.
2. With a grammar: the crate in both `Cargo.toml` files, a `lang-*` feature and an arm in `load`.
   Without one the language still gets its server.
3. Its server in `clycody-lsp/src/servers.rs`, or its id in an existing group.
4. A case in `clycody-lsp/tests/servers.rs`, then run the servers you have installed:
   `cargo test -p clycody-lsp --test servers -- --ignored --nocapture`

A formatter is a `Tool` and an arm of `plan` in `clycody-tui/src/format.rs`, with a case in its
`installed_formatters_work` test. It has to read stdin. If it can run code from the project, check
for that first, as `code_config` does for Prettier.

The database tests against real servers need their addresses:
`CLYCODY_TEST_DB="mysql://root:x@127.0.0.1:3306/test" cargo test -p clycody-db -- --ignored`.

A linter is a row in `clycody-lsp/src/linters.rs` and a case in the same test file. If it runs code
from the project, leave it off by default.

## Environment variables

| Variable | Effect |
|---|---|
| `CLYCODY_NO_KITTY_KEYS=1` | skip the kitty keyboard protocol |
| `CLYCODY_NO_LSP=1` | do not start language servers |
| `CLYCODY_LSP_LOG=<file>` | append every language-server event to a file |
