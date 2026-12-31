//! What clycody needs from any coding agent, whatever CLI provides it.
//!
//! An [`AgentProfile`] says how to start an agent and which [`Transport`] it
//! speaks. A driver (one per transport, not one per agent) consumes
//! [`AgentCommand`]s and produces [`AgentEvent`]s, like `clycody-lsp` does for
//! language servers. The UI only sees these types.
//!
//! No driver exists yet; see `docs/protocol-agent.md`.

use std::path::PathBuf;

/// How clycody talks to an agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// Agent Client Protocol: JSON-RPC over stdio, with structured edits and
    /// permission requests.
    Acp,
    /// The agent's own terminal UI inside a clycody pane. Works with any CLI,
    /// but it edits files on disk, so changes are reviewed afterwards.
    Terminal,
}

/// How to start an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    /// Name shown in the UI and used in the config.
    pub name: String,
    /// Executable.
    pub command: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Protocol.
    pub transport: Transport,
}

impl AgentProfile {
    /// Built-in profiles. Any other agent is a profile from the user config.
    pub fn builtin() -> Vec<Self> {
        const TABLE: &[(&str, &str, &[&str], Transport)] = &[
            ("claude", "claude", &[], Transport::Terminal),
            ("codex", "codex", &[], Transport::Terminal),
            ("copilot", "copilot", &["--acp", "--stdio"], Transport::Acp),
            ("gemini", "gemini", &["--acp"], Transport::Acp),
            ("opencode", "opencode", &["acp"], Transport::Acp),
            ("aider", "aider", &[], Transport::Terminal),
            ("hermes", "hermes", &[], Transport::Terminal),
        ];
        TABLE
            .iter()
            .map(|(name, command, args, transport)| Self {
                name: name.to_string(),
                command: command.to_string(),
                args: args.iter().map(ToString::to_string).collect(),
                transport: *transport,
            })
            .collect()
    }
}

/// Messages to a running agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCommand {
    /// Send a prompt.
    Prompt(String),
    /// Stop the current turn.
    Cancel,
    /// Answer [`AgentEvent::Permission`]; `None` dismisses it.
    Permission {
        /// Request being answered.
        request: u64,
        /// Chosen [`PermissionOption::id`].
        option: Option<String>,
    },
    /// Raw key input ([`Transport::Terminal`] only).
    Input(Vec<u8>),
}

/// Messages from a running agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEvent {
    /// Ready for prompts.
    Ready,
    /// Part of the answer.
    Text(String),
    /// Progress of a tool the agent runs.
    Tool {
        /// Agent-chosen id; later events with the same id update the entry.
        id: String,
        /// What it is doing.
        title: String,
        /// Finished, successfully or not.
        done: bool,
    },
    /// New content for a file. It becomes hunks to review, never a direct write.
    Edit {
        /// Absolute path; must be checked against the workspace root.
        path: PathBuf,
        /// Complete new text.
        text: String,
    },
    /// The agent waits for a decision.
    Permission {
        /// Id to answer with.
        request: u64,
        /// What it wants to do.
        title: String,
        /// Possible answers.
        options: Vec<PermissionOption>,
    },
    /// Raw terminal output ([`Transport::Terminal`] only).
    Output(Vec<u8>),
    /// The turn ended; the agent accepts another prompt.
    TurnEnded,
    /// The process ended, with the reason if it failed.
    Exited(Option<String>),
}

/// One answer to a permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    /// Id sent back to the agent.
    pub id: String,
    /// Label.
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_are_unique_and_cover_both_transports() {
        let profiles = AgentProfile::builtin();
        let mut names: Vec<_> = profiles.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), profiles.len());
        for t in [Transport::Acp, Transport::Terminal] {
            assert!(profiles.iter().any(|p| p.transport == t), "{t:?}");
        }
        let opencode = profiles.iter().find(|p| p.name == "opencode").unwrap();
        assert_eq!(opencode.args, ["acp"]);
    }
}
