# Agent protocol

**Status:** only the interface exists (`clycody-agent/src/driver.rs`). No agent is started yet.

## Any CLI agent

clycody adapts to the agent CLI you already use instead of shipping its own. There is one driver per
*transport*, not per agent, so a new agent is only a profile: a name, a command, its arguments and a
transport.

| Transport | For | clycody gets | Edits |
|---|---|---|---|
| `Acp` | agents that speak the [Agent Client Protocol](https://agentclientprotocol.com) (JSON-RPC over stdio) | text, tool progress, edits, permission requests | proposals, reviewed **before** they reach a buffer |
| `Terminal` | any other CLI | its own terminal UI in a pane (PTY) | written to disk by the agent, reviewed **afterwards** against a snapshot |

Built-in profiles: `opencode acp`, `gemini --acp`, `copilot --acp --stdio` over ACP; `claude` and
`codex` in a terminal. Claude Code and Codex have no ACP mode of their own, but have adapters
([claude-agent-acp](https://github.com/zed-industries/claude-agent-acp),
[codex-acp](https://github.com/agentclientprotocol/codex-acp)) that a user profile can point to.
Planned config:

```toml
[agent.profiles.my-agent]
command = "my-agent"
args = ["acp"]
transport = "acp"              # "acp" | "terminal"
```

Limits to design around:

- An ACP agent runs its own tools. It *may* ask permission and *may* write through the client, but
  nothing forces it to, so ACP also needs the after-the-fact snapshot review as a safety net.
- `fs/read_text_file` must serve unsaved buffers. It and `fs/write_text_file` must check that the
  path is inside the workspace, and apply the deny globs.
- Profiles run programs, so a project config can only define them in a trusted workspace.

Steps, each its own PR: PTY pane (shared with the integrated terminal), ACP driver, profiles in the
config, hunk review.

## Principle

**Agents never mutate buffers directly** — they send *proposals*, applied through the same versioned
state machine as user edits. The sections below describe the full design.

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
