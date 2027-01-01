//! Headless combat rules engine for Akashic Decarder.
//!
//! See `docs/superpowers/specs/2026-12-17-combat-system-design.md` for the rules.

mod battle;
mod config;
mod data;
mod event;
mod ids;
mod info;
mod library;
mod script;
mod text;

pub use battle::{
    AbilityInfo, Action, ActionError, AttackDecl, Battle, BattleSetup, Outcome, Phase, PlayerSetup,
    SetupError, Status, Temporary, Unit, UnitSource,
};
pub use config::RulesConfig;
pub use data::{
    AbilityText, AttackTargetRule, CardDef, CardKind, CardText, Intent, IntentTarget, KeywordDef,
    KeywordRef, MonsterDef, TargetKind, Token,
};
pub use event::Event;
pub use ids::{CardInstanceId, ENEMY_SIDE, PLAYER_SIDE, Row, SideId, UnitId};
pub use info::{card_info, keyword_info};
pub use library::{CardLibrary, LibrarySources, LoadError};
pub use script::strip_comments;
pub use text::{human_card_text, keyword_hover_text, render_human, render_text};
