# Agent protocol

Agents are transport-agnostic drivers (stdio JSON-RPC, Unix socket, local HTTP/SSE). **Agents never
mutate buffers directly** — they send *proposals*, applied through the same versioned state machine
as user edits.

## Lifecycle

- **Handshake:** agent declares capabilities (`streaming_tokens`, `unified_diff`, `file_search`, `shell_exec`, `cancellation`).
- **Jobs:** each prompt creates an `AgentJobId` with its own `CancellationToken`, cwd and revision snapshot.
- **Panes:** a job is bound to a dock tab or split; editor keybindings stay intact.

## Context manifest

Tiered sources, in priority order:

1. Pinned/active: cursor window, selection, open tabs in the focused split.
2. Diagnostics near the cursor / in modified files.
3. Structural: symbol outline / repo map instead of full files.
4. On demand: agent calls `read_range(doc, range)` or `grep(pattern)`.

- Hard byte/token budgets per file and per job; omitted middles are marked explicitly.
- Deny layer (`.env*`, `*.pem`, SSH keys, configured globs) applied **before** serialization.

```rust
pub struct ContextManifest {
    pub workspace_root: PathBuf,
    pub active_doc: Option<DocId>,
    pub selection: Option<(usize, usize)>,
    pub pinned_docs: Vec<DocId>,
    pub max_bytes: usize,
}
```

## Diff review

Each `PatchHunk { id, doc_id, base_version, old_lines, new_lines, diff_text }` is bound to a base revision.

| State | Meaning | UI |
|---|---|---|
| Ready | Applies cleanly | one-key accept |
| Shifted | Offsets moved, context still matches | auto-rebase preview |
| Conflicted | User edited the overlapping range | apply blocked; conflict view |

- Keys: `a` accept, `r` reject, `n`/`p` next/prev, `e` edit hunk; mouse targets for each.
- Accepted hunks of one pass form a single `UndoGroup`.
- Unaccepted hunks stay in a review queue across tab switches; never restored across restarts.

## Command sandbox

| Tier | Examples | Default |
|---|---|---|
| ReadOnly | `rg`, `git status`, `git diff` | auto-allowed in workspace |
| Prompt | `cargo test`, installs, scripts, writes outside open buffers | ask |
| Deny | destructive patterns, credential paths, exfiltration | blocked unless overridden |

Approval policies: `strict`, `balanced` (default), `trusted_repo` (requires workspace trust).

Execution boundaries:

- cwd forced inside workspace root; strip `*_TOKEN`, `*_SECRET`, cloud creds unless allowlisted.
- Wall-clock timeout, output byte cap, process-group kill (SIGTERM → SIGKILL).
- Where available: landlock/seccomp/namespaces (Linux), `sandbox-exec` (macOS), or a container driver.
- Audit ledger per project: `(job_id, timestamp, argv, cwd, exit_code, approved_by)`.

```rust
pub enum AgentProposal {
    PatchSet { job: AgentJobId, hunks: Vec<PatchHunk> },
    CommandRequest { job: AgentJobId, cmd_id: u64, argv: Vec<String>, cwd: PathBuf, mutates_fs: bool },
}
```
