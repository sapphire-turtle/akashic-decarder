//! Totals over many battles.

use std::fmt::Write;

use crate::driver::{BattleReport, BattleResult};

#[derive(Clone, Debug, Default)]
pub struct Summary {
    games: u32,
    victories: u32,
    defeats: u32,
    aborted: u32,
    turns: u64,
    hp_on_victory: u64,
    rejected: u64,
    nudges: u64,
    fallbacks: u64,
}

impl Summary {
    pub fn add(&mut self, r: &BattleReport) {
        self.games += 1;
        match r.result {
            BattleResult::Victory { player_hp } => {
                self.victories += 1;
                self.hp_on_victory += u64::from(player_hp);
            }
            BattleResult::Defeat => self.defeats += 1,
            BattleResult::Aborted(_) => self.aborted += 1,
        }
        self.turns += u64::from(r.turns);
        self.rejected += u64::from(r.rejected);
        self.nudges += u64::from(r.nudges);
        self.fallbacks += u64::from(r.fallbacks);
    }

    pub fn render(&self) -> String {
        let avg = |total: u64, n: u32| {
            if n == 0 {
                "-".to_string()
            } else {
                format!("{:.1}", total as f64 / f64::from(n))
            }
        };
        let mut out = String::new();
        let _ = writeln!(out, "games: {}", self.games);
        let _ = writeln!(out, "victories: {}", self.victories);
        let _ = writeln!(out, "defeats: {}", self.defeats);
        let _ = writeln!(out, "aborted: {}", self.aborted);
        let _ = writeln!(out, "avg turns: {}", avg(self.turns, self.games));
        let _ = writeln!(
            out,
            "avg HP left on victory: {}",
            avg(self.hp_on_victory, self.victories)
        );
        let _ = writeln!(out, "rejected calls: {}", self.rejected);
        let _ = writeln!(out, "nudges: {}", self.nudges);
        let _ = writeln!(out, "fallbacks: {}", self.fallbacks);
        out
    }
}
