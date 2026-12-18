//! The battle phase: who can attack whom, and simultaneous damage resolution.

use std::collections::HashSet;

use super::{Battle, Phase};
use crate::{ActionError, AttackDecl, Event, Keyword, PLAYER_SIDE, Row, UnitId};

impl Battle {
    /// Alive, not summoning-sick, and in the front row or Ranged.
    pub fn can_attack(&self, unit: UnitId) -> bool {
        self.unit(unit).is_some_and(|u| {
            !u.summoning_sick && (u.row == Row::Front || u.has_keyword(Keyword::Ranged))
        })
    }

    /// Opposing units the attacker may target: the front row, plus the back row when the
    /// front row is empty or the attacker is Ranged. Ordered by id.
    pub fn attackable_targets(&self, attacker: UnitId) -> Vec<UnitId> {
        let Some(a) = self.unit(attacker) else {
            return Vec::new();
        };
        let opponents = || self.units.iter().filter(move |u| u.side != a.side);
        let front_empty = !opponents().any(|u| u.row == Row::Front);
        let reach_back = front_empty || a.has_keyword(Keyword::Ranged);
        opponents()
            .filter(|u| u.row == Row::Front || reach_back)
            .map(|u| u.id)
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
        options.sort_by_key(|(id, _)| std::cmp::Reverse(self.unit(*id).map_or(0, |u| u.attack())));
        let mut remaining: Vec<(UnitId, i64)> = self
            .units
            .iter()
            .filter(|u| u.side != PLAYER_SIDE)
            .map(|u| (u.id, u.hp as i64))
            .collect();
        let mut plan = Vec::new();
        for (attacker, targets) in options {
            let a = self.unit(attacker).expect("listed");
            let left = |t: &UnitId| {
                remaining
                    .iter()
                    .find(|(id, _)| id == t)
                    .map_or(0, |(_, hp)| *hp)
            };
            let damage_to = |t: &UnitId| {
                let defense = self.unit(*t).map_or(0, |u| u.defense()) as i64;
                (a.attack() as i64 - defense).max(0)
            };
            let safe = |t: &UnitId| {
                let counter = self
                    .unit(*t)
                    .filter(|u| u.has_keyword(Keyword::Counter))
                    .map_or(0, |u| u.attack().saturating_sub(a.defense()));
                counter < a.hp
            };
            let pool: Vec<UnitId> = targets
                .iter()
                .copied()
                .filter(|t| left(t) > 0 && safe(t))
                .collect();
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
                return Err(ActionError::UnreachableTarget {
                    attacker: d.attacker,
                    target: d.target,
                });
            }
        }
        Ok(())
    }

    pub(crate) fn declare_attacks(&mut self, decls: Vec<AttackDecl>) -> Vec<Event> {
        let hits = decls
            .iter()
            .map(|d| {
                (
                    d.attacker,
                    d.target,
                    self.unit(d.attacker).expect("validated").attack(),
                )
            })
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
            events.push(Event::Attacked {
                attacker,
                target,
                damage: amount,
            });
            damage.push((target, amount));
            if let Some(t) = self
                .unit(target)
                .filter(|t| t.has_keyword(Keyword::Counter))
            {
                damage.push((attacker, t.attack()));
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
