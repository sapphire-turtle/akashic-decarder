//! Headless combat rules engine for Akashic Decarder.
//!
//! See `docs/superpowers/specs/2026-12-17-combat-system-design.md` for the rules.

mod battle;
mod config;
mod data;
mod ids;
mod event;
mod library;
#[allow(dead_code)] // The card library uses the script engine from a later commit on.
mod script;
mod text;

pub use config::RulesConfig;
pub use data::{
    AttackTargetRule, CardDef, CardKind, Effect, Intent, IntentTarget, Keyword, MonsterDef,
    TargetKind, Token,
};
pub use ids::{CardInstanceId, ENEMY_SIDE, PLAYER_SIDE, Row, SideId, UnitId};
pub use library::{CardLibrary, LoadError};
pub use battle::{Action, ActionError, AttackDecl, Battle, BattleSetup, Outcome, Phase, PlayerSetup, SetupError, Unit, UnitSource};
pub use event::Event;
pub use script::strip_comments;
pub use text::render_text;
