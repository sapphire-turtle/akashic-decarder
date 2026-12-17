//! AI players for Akashic Decarder.
//!
//! The [`Table`] wraps one battle and exposes it as three tools. Players (LLM
//! backends or deterministic stand-ins) call those tools one turn at a time.
//! See `docs/superpowers/specs/2026-12-17-ai-player-design.md`.

mod prompt;
mod setup;
mod table;

pub use prompt::{SYSTEM_PROMPT, actions_text, describe_action, turn_prompt};
pub use setup::sample_battle;
pub use table::{CallRecord, Limits, Table, TableStats, ToolResult, ToolSpec, parse_unit, tool_specs};
