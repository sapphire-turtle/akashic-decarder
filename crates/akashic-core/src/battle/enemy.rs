//! End of the player's turn, the monsters' turn, and the start of the next player turn.

use super::{Battle, Phase, UnitSource};
use crate::{
    AttackTargetRule, CardKind, ENEMY_SIDE, Event, Intent, IntentTarget, PLAYER_SIDE, Token, UnitId,
};

impl Battle {
    /// Discard the hand, run the monsters' turn, then start the next player turn.
    /// Stops as soon as the battle is decided.
    pub(crate) fn end_player_turn(&mut self) -> Vec<Event> {
        let discarded = std::mem::take(&mut self.hand);
        self.discard.extend(&discarded);
        let mut events = vec![Event::HandDiscarded(discarded)];

        events.extend(self.monster_turn());
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        events.extend(self.advance_intents());

        self.turn += 1;
        for u in self.units.iter_mut().filter(|u| u.side == PLAYER_SIDE) {
            u.summoning_sick = false;
        }
        events.extend(self.start_player_turn());
        events
    }

    fn monster_ids(&self) -> Vec<UnitId> {
        self.units
            .iter()
            .filter(|u| u.side == ENEMY_SIDE)
            .map(|u| u.id)
            .collect()
    }

    /// Token intents apply first (in id order), then all attack intents resolve as one batch.
    fn monster_turn(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let monsters = self.monster_ids();
        let intents: Vec<(UnitId, Intent)> = monsters
            .iter()
            .filter_map(|&m| self.intent(m).map(|i| (m, *i)))
            .collect();

        for &(monster, intent) in &intents {
            if let Intent::AddToken { token, to } = intent {
                let targets = match to {
                    IntentTarget::SelfUnit => vec![monster],
                    IntentTarget::AllAllies => monsters.clone(),
                };
                for t in targets {
                    let unit = self.unit_mut(t).expect("alive");
                    unit.tokens.push(token);
                    events.push(Event::TokenAdded { unit: t, token });
                }
            }
        }

        let hits: Vec<(UnitId, UnitId, u32)> = intents
            .iter()
            .filter_map(|&(monster, intent)| {
                let Intent::Attack { .. } = intent else {
                    return None;
                };
                let target = self.monster_target(monster)?;
                Some((monster, target, self.intent_damage(monster)?))
            })
            .collect();
        if !hits.is_empty() {
            events.extend(self.resolve_attacks(hits));
        }
        events
    }

    /// Damage the monster's telegraphed attack will deal before defense: the intent's damage
    /// plus the monster's Attack tokens. `None` if its next intent is not an attack.
    pub fn intent_damage(&self, monster: UnitId) -> Option<u32> {
        let Intent::Attack { damage } = *self.intent(monster)? else {
            return None;
        };
        let bonus: i64 = self
            .unit(monster)?
            .tokens
            .iter()
            .map(|t| {
                if let Token::Attack(n) = t {
                    *n as i64
                } else {
                    0
                }
            })
            .sum();
        Some((damage as i64 + bonus).max(0) as u32)
    }

    /// The target a monster's attack picks by its rule, or `None` if it cannot attack.
    fn monster_target(&self, monster: UnitId) -> Option<UnitId> {
        if !self.can_attack(monster) {
            return None;
        }
        let targets = self.attackable_targets(monster);
        let UnitSource::Monster(id) = &self.unit(monster)?.source else {
            return None;
        };
        let rule = self.library.monster(id)?.target_rule;
        match rule {
            AttackTargetRule::First => targets.first().copied(),
            AttackTargetRule::LowestHp => targets
                .iter()
                .copied()
                .min_by_key(|t| (self.unit(*t).map_or(u32::MAX, |u| u.hp), t.0)),
            AttackTargetRule::PreferPlayer => {
                let player = self.player_id();
                if targets.contains(&player) {
                    Some(player)
                } else {
                    targets.first().copied()
                }
            }
        }
    }

    /// Every surviving monster moves to its next intent (cyclic) and telegraphs it.
    fn advance_intents(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for m in self.monster_ids() {
            let UnitSource::Monster(id) = &self.unit(m).expect("alive").source else {
                continue;
            };
            let count = self.library.monster(id).map_or(1, |d| d.intents.len());
            let unit = self.unit_mut(m).expect("alive");
            let next = unit.intent_index.map_or(0, |i| (i + 1) % count);
            unit.intent_index = Some(next);
            if let Some(intent) = self.intent(m) {
                events.push(Event::IntentTelegraphed {
                    unit: m,
                    intent: *intent,
                });
            }
        }
        events
    }

    /// Total upkeep of the player's creatures.
    pub(crate) fn upkeep(&self) -> u32 {
        self.units
            .iter()
            .filter(|u| u.side == PLAYER_SIDE)
            .filter_map(|u| match u.source {
                UnitSource::Creature(card) => match self.card_def(card).kind {
                    CardKind::Creature { upkeep, .. } => Some(upkeep),
                    _ => None,
                },
                _ => None,
            })
            .sum()
    }
}
