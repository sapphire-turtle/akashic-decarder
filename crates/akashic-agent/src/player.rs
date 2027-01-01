//! The player abstraction and the deterministic players.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;

use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde_json::{Value, json};

use crate::table::Table;

/// How long one request to a backend may take before the battle is aborted.
pub const DEFAULT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A failure of the backend itself (network, agent crash). Aborts the battle.
#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("{0}")]
    Backend(String),
}

/// Something that plays turns by calling tools on a [`Table`].
pub trait Player: Send {
    /// Called once before the first turn of a battle.
    fn begin_battle<'a>(&'a mut self, table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>>;
    /// Run the AI on `prompt` until it stops calling tools. Tool calls go to `table`.
    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>>;
}

/// Takes random listed actions until its turn ends. A baseline and a test double.
pub struct RandomPlayer {
    rng: ChaCha8Rng,
}

impl RandomPlayer {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: ChaCha8Rng::seed_from_u64(seed ^ 0x5eed),
        }
    }
}

impl Player for RandomPlayer {
    fn begin_battle<'a>(&'a mut self, _table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async { Ok(()) })
    }

    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        _prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async move {
            while !table.turn_over() && table.aborted().is_none() {
                let n = table.action_count();
                if n == 0 {
                    break;
                }
                let i = self.rng.random_range(0..n);
                table.call("take_action", &json!({"action": i, "reason": "random"}));
            }
            Ok(())
        })
    }
}

/// Plays a fixed script: one list of tool calls per `play_turn`.
pub struct ScriptedPlayer {
    turns: VecDeque<Vec<(String, Value)>>,
}

impl ScriptedPlayer {
    pub fn new(turns: Vec<Vec<(String, Value)>>) -> Self {
        Self {
            turns: turns.into(),
        }
    }
}

impl Player for ScriptedPlayer {
    fn begin_battle<'a>(&'a mut self, _table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async { Ok(()) })
    }

    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        _prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async move {
            let calls = self
                .turns
                .pop_front()
                .ok_or_else(|| PlayerError::Backend("script exhausted".into()))?;
            for (tool, args) in calls {
                table.call(&tool, &args);
            }
            Ok(())
        })
    }
}
