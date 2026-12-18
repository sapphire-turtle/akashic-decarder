use serde::{Deserialize, Serialize};

use crate::Row;

/// Tunable numbers of the rules. All values are provisional and set by balance tuning.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesConfig {
    pub hand_size: usize,
    pub max_energy: u32,
    pub front_cap: usize,
    pub back_cap: usize,
    pub stock_slots: usize,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            hand_size: 5,
            max_energy: 3,
            front_cap: 3,
            back_cap: 3,
            stock_slots: 3,
        }
    }
}

impl RulesConfig {
    /// Maximum number of units one side may have in `row`.
    pub fn row_cap(&self, row: Row) -> usize {
        match row {
            Row::Front => self.front_cap,
            Row::Back => self.back_cap,
        }
    }
}
