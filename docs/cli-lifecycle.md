# CLI lifecycle, workspace trust & shutdown

`clycody-cli` is the composition root.

## Startup (trust first)

1. Parse flags, canonicalize `workspace_root` (default `.`), compute `WorkspaceId` (hash of canonical path + git root).
2. Load user config and the trust store.
3. Evaluate trust:
   - trusted with matching policy fingerprint → full project merge;
   - otherwise → safe-only subset + non-blocking `AppEvent::TrustPrompt` (or `--trust`).
4. Allocate bounded channels; enter `TerminalGuard` (raw mode, SGR mouse, alt screen); install a
   panic hook that restores the terminal before printing.
5. Start tokio, attach LSP/agent supervisors lazily, run the UI loop on its own OS thread.

## Trust store

`$XDG_DATA_HOME/clycody/trusted_workspaces.toml` — outside the repo so a commit can't approve itself.

```toml
version = 1

[[entries]]
workspace_id = "sha256:9f86d081..."
canonical_path = "/home/user/src/clycody"
trusted_at_unix = 1767110400
policy_fingerprint = "blake3:4a1c..."  # hash of security-sensitive project config fields
allow_project_agent_drivers = true
allow_trusted_repo_policy = false
```

- Atomic writes (temp file → fsync → rename).
- Fingerprint change (driver, sandbox, approval policy) → downgrade to safe-only and re-prompt.
- Revocation: `clycody trust revoke <path>` and a palette command.

## Shutdown

Idempotent (quit command, SIGINT/SIGTERM, channel disconnect, panic) and bounded by a hard timeout.

1. Set `ShutdownFlag`, cancel the root `CancellationToken`.
2. Close `io_tx`; cancel agent jobs; send LSP `shutdown` + `exit` (~500 ms); SIGTERM → grace → SIGKILL process groups.
3. UI thread stops, writes the session snapshot; `TerminalGuard::drop` restores the terminal.
4. Join runtime and reader threads with a watchdog fallback.

Edge cases:

- Dirty buffers → one prompt: Save All / Discard / Cancel. A second SIGINT forces exit.
- Spawn children with `process_group(0)` (Unix) / job objects (Windows) to reap grandchildren.
- Signals handled in a tokio task calling `shutdown.trigger()` — no allocation in raw handlers.
