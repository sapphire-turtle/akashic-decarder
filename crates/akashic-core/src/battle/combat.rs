//! The battle phase: who can attack whom, and simultaneous damage resolution.

use std::collections::HashSet;

use super::{Battle, Phase};
use crate::{ActionError, AttackDecl, Event, PLAYER_SIDE, UnitId};

impl Battle {
    /// Opposing units the attacker can reach and may target, ordered by id.
    pub fn attackable_targets(&self, attacker: UnitId) -> Vec<UnitId> {
        let Some(a) = self.unit(attacker) else { return Vec::new() };
        self.units
            .iter()
            .filter(|u| u.side != a.side)
            .map(|u| u.id)
            .filter(|&t| self.can_reach(attacker, t) && self.can_be_targeted(t, attacker, None))
            .collect()
    }

    /// Every player-side unit that can attack now, with its targets.
    pub fn attack_options(&self) -> Vec<(UnitId, Vec<UnitId>)> {
        self.units
            .iter()
            .filter(|u| u.side == PLAYER_SIDE && self.can_attack(u.id))
            .map(|u| (u.id, self.attackable_targets(u.id)))
            .filter(|(_, t)| !t.is_empty())
            .collect()
    }

    /// Assigns targets so that no damage is wasted: an attacker is left out when every target
    /// it can reach is already doomed, and never attacks a Counter unit whose counter would
    /// kill it.
    pub fn auto_attack_plan(&self) -> Vec<AttackDecl> {
        let mut options = self.attack_options();
        options.sort_by_key(|(id, _)| std::cmp::Reverse(self.attack(*id)));
        let mut remaining: Vec<(UnitId, i64)> = self
            .units
            .iter()
            .filter(|u| u.side != PLAYER_SIDE)
            .map(|u| (u.id, u.hp as i64))
            .collect();
        let mut plan = Vec::new();
        for (attacker, targets) in options {
            let a = self.unit(attacker).expect("listed");
            let a_attack = self.attack(attacker) as i64;
            let a_defense = self.defense(attacker);
            let left = |t: &UnitId| remaining.iter().find(|(id, _)| id == t).map_or(0, |(_, hp)| *hp);
            let damage_to = |t: &UnitId| {
                let defense = self.defense(*t) as i64;
                (a_attack - defense).max(0)
            };
            let safe = |t: &UnitId| {
                let counter = if self.has_keyword(*t, "counter") {
                    self.attack(*t).saturating_sub(a_defense)
                } else {
                    0
                };
                counter < a.hp
            };
            let pool: Vec<UnitId> = targets.iter().copied().filter(|t| left(t) > 0 && safe(t)).collect();
            // Prefer a kill with the least excess; otherwise hit the weakest remaining target.
            let Some(target) = pool
                .iter()
                .copied()
                .filter(|t| damage_to(t) >= left(t))
                .min_by_key(|t| (damage_to(t) - left(t), t.0))
                .or_else(|| pool.iter().copied().min_by_key(|t| (left(t), t.0)))
            else {
                continue;
            };
            let dealt = damage_to(&target);
            if let Some(entry) = remaining.iter_mut().find(|(id, _)| *id == target) {
                entry.1 -= dealt;
            }
            plan.push(AttackDecl { attacker, target });
        }
        plan.sort_by_key(|d| d.attacker);
        plan
    }

    pub(crate) fn validate_attacks(&self, decls: &[AttackDecl]) -> Result<(), ActionError> {
        let mut seen = HashSet::new();
        for d in decls {
            let own = self.unit(d.attacker).is_some_and(|u| u.side == PLAYER_SIDE);
            if !own || !self.can_attack(d.attacker) {
                return Err(ActionError::InvalidAttacker(d.attacker));
            }
            if !seen.insert(d.attacker) {
                return Err(ActionError::DuplicateAttacker(d.attacker));
            }
            if !self.attackable_targets(d.attacker).contains(&d.target) {
                return Err(ActionError::UnreachableTarget { attacker: d.attacker, target: d.target });
            }
        }
        Ok(())
    }

    pub(crate) fn declare_attacks(&mut self, decls: Vec<AttackDecl>) -> Vec<Event> {
        let hits = decls
            .iter()
            .map(|d| (d.attacker, d.target, self.attack(d.attacker)))
            .collect();
        let mut events = self.resolve_attacks(hits);
        if self.phase == Phase::PlayerTurn {
            events.extend(self.end_player_turn());
        }
        events
    }

    /// Resolves (attacker, target, damage) hits and Counter damage all at once, then removes
    /// the dead. The order of hits never changes the result.
    pub(crate) fn resolve_attacks(&mut self, hits: Vec<(UnitId, UnitId, u32)>) -> Vec<Event> {
        let mut events = Vec::new();
        let mut damage: Vec<(UnitId, u32)> = Vec::new();
        for (attacker, target, amount) in hits {
            events.push(Event::Attacked { attacker, target, damage: amount });
            damage.push((target, amount));
            if self.unit(target).is_some() && self.has_keyword(target, "counter") {
                damage.push((attacker, self.attack(target)));
            }
        }
        for (unit, amount) in damage {
            events.extend(self.deal_damage(unit, amount));
        }
        events.extend(self.finish_batch());
        events
    }

    /// Test aid: lets freshly summoned creatures attack without playing a full round.
    #[doc(hidden)]
    pub fn debug_clear_summoning_sickness(&mut self) {
        for u in &mut self.units {
            u.summoning_sick = false;
        }
    }
}
