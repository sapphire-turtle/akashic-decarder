//! Runs a battle turn by turn against a player.

use akashic_core::{Battle, Outcome, Phase};

use crate::player::Player;
use crate::prompt::turn_prompt;
use crate::table::{CallRecord, Limits, Table};

/// Sent when the AI stopped calling tools before its turn ended.
pub const NUDGE: &str = "Your turn is not over. Use the tools to act.";
const MAX_NUDGES: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BattleResult {
    Victory {
        player_hp: u32,
    },
    Defeat,
    /// The battle did not finish: backend error or call cap.
    Aborted(String),
}

#[derive(Clone, Debug)]
pub struct BattleReport {
    pub seed: u64,
    pub result: BattleResult,
    /// Turns the AI was asked to play.
    pub turns: u32,
    pub calls: u32,
    pub rejected: u32,
    pub nudges: u32,
    pub fallbacks: u32,
    pub log: Vec<CallRecord>,
    /// Every prompt sent to the player, with its turn number.
    pub prompts: Vec<(u32, String)>,
    /// The AI's own message text, with its turn number, as the table recorded it.
    pub messages: Vec<(u32, String)>,
}

/// Play one battle to the end (or until it is aborted).
pub async fn play_battle(
    battle: Battle,
    seed: u64,
    player: &mut dyn Player,
    limits: Limits,
) -> BattleReport {
    let table = Table::new(battle, seed, limits);
    let mut turns = 0;
    let mut nudges = 0;
    let mut prompts = Vec::new();
    let result = 'battle: {
        if let Err(e) = player.begin_battle(&table).await {
            break 'battle BattleResult::Aborted(e.to_string());
        }
        loop {
            if let Phase::Finished(outcome) = table.phase() {
                break 'battle match outcome {
                    Outcome::Victory { player_hp } => BattleResult::Victory { player_hp },
                    Outcome::Defeat => BattleResult::Defeat,
                    Outcome::Fault => BattleResult::Aborted(format!(
                        "script fault: {}",
                        table.fault().unwrap_or_default()
                    )),
                };
            }
            table.begin_turn();
            turns += 1;
            let prompt = turn_prompt(&table.board(), table.turn());
            let mut text: &str = &prompt;
            let mut turn_nudges = 0;
            loop {
                prompts.push((table.turn(), text.to_string()));
                if let Err(e) = player.play_turn(&table, text).await {
                    break 'battle BattleResult::Aborted(e.to_string());
                }
                if let Some(reason) = table.aborted() {
                    break 'battle BattleResult::Aborted(reason);
                }
                if table.turn_over() {
                    break;
                }
                if turn_nudges == MAX_NUDGES {
                    table.play_fallback();
                    break;
                }
                turn_nudges += 1;
                nudges += 1;
                text = NUDGE;
            }
        }
    };
    let stats = table.stats();
    BattleReport {
        seed,
        result,
        turns,
        calls: stats.calls,
        rejected: stats.rejected,
        nudges,
        fallbacks: stats.fallbacks,
        log: table.take_log(),
        prompts,
        messages: table.take_messages(),
    }
}
