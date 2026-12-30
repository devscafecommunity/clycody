# Sessions & crash recovery

Layout snapshots (how the workspace looked) are separate from recovery journals (unsaved edits).
Both live outside the repo, keyed by `WorkspaceId`.

```
$XDG_DATA_HOME/clycody/sessions/<workspace_id>/
├── session.toml        last clean layout, tabs, dock sizes, folds
├── lock.json           pid, start_unix, hostname
└── recovery/
    ├── manifest.json   unsaved buffers + base file metadata
    └── doc_<id>.wal    append-only edit journal
```

- Clean exit: write `session.toml`, remove recovery entries for saved/discarded buffers.
- Crash: `recovery/` survives; next launch checks `lock.json` and offers recovery without touching workspace files.

## `session.toml`

```toml
version = 1
saved_at_unix = 1767110400

[docks]
left_open = true
left_width = 26
bottom_open = false
bottom_height = 12

[layout]
root = { split = { axis = "vertical", ratio = 0.5, first = { leaf = 1 }, second = { leaf = 2 } } }

[[panes]]
id = 1
active_tab = 0

  [[panes.tabs]]
  path = "crates/clycody-core/src/lib.rs"
  cursor_line = 42
  cursor_col = 8
  scroll_line = 20
  collapsed_lines = [12, 88]
```

- Missing files are skipped, never fatal.
- Ratios and minimum sizes are re-clamped to the current terminal.
- Agent jobs and unapplied hunks are never restored.

## WAL (`doc_<id>.wal`)

Debounced flush (250–500 ms after edits, and before agent batches).

- **Header:** magic `CLYCWAL1`, path (or untitled UUID), `base_mtime_ns`, `base_len`, `base_blake3`, `base_version`.
- **Records:** `EditGroup { group_id, source, version, ops }`, `Checkpoint { version, full_blake3 }`, `Saved { version, disk_blake3 }`.
- Per-record CRC32; a torn tail is truncated to the last valid frame with a warning.
- Compaction writes a temp file then swaps.

## Restore rules

| Disk vs recovery | Default | Actions |
|---|---|---|
| Disk unchanged | Open as `[Recovered]` (dirty) | Accept, Diff, Discard |
| Disk changed after crash | No silent overwrite; conflict review | Keep disk, Apply recovery, Diff tab |
| Deleted on disk | Orphan buffer `MissingOnDisk` | Save As, Discard |
| Corrupt WAL | Last valid checkpoint + warning | Inspect, Discard |

- Never auto-save on restore.
- `lock.json` is stale when its PID is dead (check start time against PID reuse); show a banner, not a modal.
