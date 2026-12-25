//! End of the player's turn, the monsters' turn, and the start of the next player turn.

use super::hooks::Hit;
use super::{Battle, Phase, Temporary, UnitSource};
use crate::{AttackTargetRule, ENEMY_SIDE, Event, Intent, IntentTarget, PLAYER_SIDE, UnitId};

impl Battle {
    /// The player side's `on_turn_end` and status countdown, discard the hand, run the
    /// monsters' turn, then start the next player turn. Stops as soon as the battle is decided.
    pub(crate) fn end_player_turn(&mut self) -> Vec<Event> {
        let mut events = self.dispatch_side(PLAYER_SIDE, "on_turn_end");
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        events.extend(self.count_down_statuses(PLAYER_SIDE));
        let discarded = std::mem::take(&mut self.hand);
        self.discard.extend(&discarded);
        events.push(Event::HandDiscarded(discarded));

        events.extend(self.monster_turn());
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        events.extend(self.advance_intents());

        self.turn += 1;
        for u in self.units.iter_mut().filter(|u| u.side == PLAYER_SIDE) {
            u.summoning_sick = false;
            u.tapped = false;
        }
        events.extend(self.start_player_turn());
        events
    }

    fn monster_ids(&self) -> Vec<UnitId> {
        self.units.iter().filter(|u| u.side == ENEMY_SIDE).map(|u| u.id).collect()
    }

    /// The enemy side's `on_turn_start`; token intents (in id order); all attack intents as
    /// one batch; `on_turn_end`; then enemy statuses count down.
    fn monster_turn(&mut self) -> Vec<Event> {
        for u in self.units.iter_mut().filter(|u| u.side == ENEMY_SIDE) {
            u.tapped = false;
        }
        let mut events = self.dispatch_side(ENEMY_SIDE, "on_turn_start");
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        let monsters = self.monster_ids();
        let intents: Vec<(UnitId, Intent)> =
            monsters.iter().filter_map(|&m| self.intent(m).map(|i| (m, *i))).collect();

        for &(monster, intent) in &intents {
            if let Intent::AddToken { token, to } = intent {
                let targets = match to {
                    IntentTarget::SelfUnit => vec![monster],
                    IntentTarget::AllAllies => monsters.clone(),
                };
                for t in targets {
                    let unit = self.unit_mut(t).expect("alive");
                    unit.temporaries.push(Temporary::Token(token));
                    events.push(Event::TokenAdded { unit: t, token });
                }
            }
        }

        let hits: Vec<Hit> = intents
            .iter()
            .filter_map(|&(monster, intent)| {
                let Intent::Attack { damage } = intent else { return None };
                let target = self.monster_target(monster)?;
                Some(Hit { from: monster, to: target, amount: self.attack_from(monster, damage as i64) })
            })
            .collect();
        if !hits.is_empty() {
            events.extend(self.resolve_attacks(hits));
        }
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        events.extend(self.dispatch_side(ENEMY_SIDE, "on_turn_end"));
        if self.phase != Phase::PlayerTurn {
            return events;
        }
        events.extend(self.count_down_statuses(ENEMY_SIDE));
        events
    }

    /// The telegraphed number of the monster's attack: the intent's damage through its
    /// `attack` layers (tokens included), then `damage_dealt` with no target, before the
    /// target's defense. `None` if its next intent is not an attack.
    pub fn intent_damage(&self, monster: UnitId) -> Option<u32> {
        let Intent::Attack { damage } = *self.intent(monster)? else { return None };
        let amount = self.damage_dealt(monster, None, self.attack_from(monster, damage as i64));
        Some(amount.clamp(0, u32::MAX as i64) as u32)
    }

    /// The target a monster's attack picks by its rule, or `None` if it cannot attack.
    fn monster_target(&self, monster: UnitId) -> Option<UnitId> {
        if !self.can_attack(monster) {
            return None;
        }
        let targets = self.attackable_targets(monster);
        let UnitSource::Monster(id) = &self.unit(monster)?.source else { return None };
        let rule = self.library.monster(id)?.target_rule;
        match rule {
            AttackTargetRule::First => targets.first().copied(),
            AttackTargetRule::LowestHp => {
                targets.iter().copied().min_by_key(|t| (self.unit(*t).map_or(u32::MAX, |u| u.hp), t.0))
            }
            AttackTargetRule::PreferPlayer => {
                let player = self.player_id();
                if targets.contains(&player) { Some(player) } else { targets.first().copied() }
            }
        }
    }

    /// Every surviving monster moves to its next intent (cyclic) and telegraphs it.
    fn advance_intents(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for m in self.monster_ids() {
            let UnitSource::Monster(id) = &self.unit(m).expect("alive").source else { continue };
            let count = self.library.monster(id).map_or(1, |d| d.intents.len());
            let unit = self.unit_mut(m).expect("alive");
            let next = unit.intent_index.map_or(0, |i| (i + 1) % count);
            unit.intent_index = Some(next);
            if let Some(intent) = self.intent(m) {
                events.push(Event::IntentTelegraphed { unit: m, intent: *intent });
            }
        }
        events
    }

    /// Total upkeep of the player's creatures.
    pub(crate) fn upkeep(&self) -> u32 {
        self.units
            .iter()
            .filter(|u| u.side == PLAYER_SIDE)
            .map(|u| self.upkeep_of(u.id))
            .fold(0u32, u32::saturating_add)
    }
}
