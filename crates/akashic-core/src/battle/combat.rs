//! The battle phase: who can attack whom, and simultaneous damage resolution.

use std::collections::HashSet;

use super::ctx::Mode;
use super::hooks::{Arg, Hit};
use super::{Battle, Phase};
use crate::{ActionError, AttackDecl, Event, PLAYER_SIDE, UnitId};

impl Battle {
    /// Opposing units the attacker can reach and may target, ordered by id.
    pub fn attackable_targets(&self, attacker: UnitId) -> Vec<UnitId> {
        let Some(a) = self.unit(attacker) else {
            return Vec::new();
        };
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
            let a_attack = self.attack(attacker) as i64;
            let left = |t: &UnitId| {
                remaining
                    .iter()
                    .find(|(id, _)| id == t)
                    .map_or(0, |(_, hp)| *hp)
            };
            let damage_to = |t: &UnitId| {
                self.damage_taken(
                    *t,
                    attacker,
                    self.damage_dealt(attacker, Some(*t), a_attack),
                )
            };
            // Try the single hit on a clone: whatever strikes back, the attacker must survive.
            let safe = |t: &UnitId| {
                let mut trial = self.clone();
                trial.resolve_attacks(vec![Hit {
                    from: attacker,
                    to: *t,
                    amount: a_attack,
                }]);
                trial.unit(attacker).is_some_and(|u| u.hp > 0)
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
            .map(|d| Hit {
                from: d.attacker,
                to: d.target,
                amount: self.attack(d.attacker) as i64,
            })
            .collect();
        let mut events = self.resolve_attacks(hits);
        if self.phase == Phase::PlayerTurn {
            events.extend(self.end_player_turn());
        }
        events
    }

    /// Resolves a batch of hits at once (spec 5.5): each declared hit may add hits through its
    /// target's `on_attacked`; then every hit's damage is computed, all of it is applied, then
    /// `on_damaged` runs and the dead are removed. The order of hits never changes the result.
    pub(crate) fn resolve_attacks(&mut self, declared: Vec<Hit>) -> Vec<Event> {
        let mut events = Vec::new();
        let mut hits = Vec::new();
        for hit in declared {
            events.push(Event::Attacked {
                attacker: hit.from,
                target: hit.to,
                damage: hit.amount.clamp(0, u32::MAX as i64) as u32,
            });
            hits.push(hit);
            let (more_events, added) =
                self.dispatch_hits(hit.to, "on_attacked", &[Arg::unit(hit.from)], Mode::Attack);
            events.extend(more_events);
            hits.extend(added);
        }
        let amounts: Vec<i64> = hits
            .iter()
            .map(|h| {
                let dealt = self.damage_dealt(h.from, Some(h.to), h.amount);
                self.damage_taken(h.to, h.from, dealt)
            })
            .collect();
        let mut dealt = Vec::with_capacity(hits.len());
        for (hit, amount) in hits.iter().zip(amounts) {
            let Some(unit) = self.unit_mut(hit.to) else {
                dealt.push(0);
                continue;
            };
            let n = (amount.clamp(0, u32::MAX as i64) as u32).min(unit.hp);
            unit.hp -= n;
            events.push(Event::Damaged {
                unit: hit.to,
                amount: n,
            });
            dealt.push(n);
        }
        for (hit, n) in hits.iter().zip(dealt) {
            if n > 0 {
                let args = [Arg::unit(hit.from), Arg::Int(n as i64)];
                events.extend(self.dispatch(hit.to, "on_damaged", &args, Mode::Act));
            }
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
