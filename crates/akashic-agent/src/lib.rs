//! AI players for Akashic Decarder.
//!
//! The [`Table`] wraps one battle and exposes it as three tools. Players (LLM
//! backends or deterministic stand-ins) call those tools one turn at a time.
//! See `docs/superpowers/specs/2026-12-17-ai-player-design.md`.

mod acp;
mod anthropic;
mod driver;
mod http;
mod openai;
mod player;
mod prompt;
mod setup;
mod summary;
mod table;

pub use acp::AcpPlayer;
pub use anthropic::{
    AnthropicConfig, AnthropicPlayer, Credentials, DEFAULT_MODEL as ANTHROPIC_DEFAULT_MODEL,
    anthropic_request,
};
pub use driver::{BattleReport, BattleResult, NUDGE, play_battle};
pub use openai::{OpenAiConfig, OpenAiPlayer, openai_tools};
pub use player::{BoxFuture, DEFAULT_TIMEOUT, Player, PlayerError, RandomPlayer, ScriptedPlayer};
pub use prompt::{SYSTEM_PROMPT, actions_text, describe_action, fence_game_data, turn_prompt};
pub use setup::{load_library, sample_battle};
pub use summary::Summary;
pub use table::{
    CallRecord, Limits, Table, TableStats, ToolResult, ToolSpec, parse_unit, tool_specs,
};
