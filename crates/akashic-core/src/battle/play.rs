//! The card phase: playing cards from hand and using stocked consumables.

use super::ctx::Mode;
use super::hooks::{Arg, HookOwner};
use super::{Battle, Outcome, Phase, Unit, UnitSource};
use crate::{
    Action, ActionError, CardInstanceId, CardKind, ENEMY_SIDE, Event, PLAYER_SIDE, Row, SideId,
    TargetKind, UnitId,
};

impl Battle {
    /// Applies an action. On error nothing changes.
    pub fn apply(&mut self, action: Action) -> Result<Vec<Event>, ActionError> {
        if matches!(self.phase(), Phase::Finished(_)) {
            return Err(ActionError::BattleOver);
        }
        let result = self.apply_action(action);
        match (result, self.settle_fault()) {
            (Ok(mut events), Some(end)) => {
                events.push(end);
                Ok(events)
            }
            (result, _) => result,
        }
    }

    fn apply_action(&mut self, action: Action) -> Result<Vec<Event>, ActionError> {
        match action {
            Action::PlayCard { card, row, target } => {
                self.validate_play(card, row, target)?;
                Ok(self.play_card(card, row, target))
            }
            Action::UseStocked { slot, target } => {
                let card = *self.stock.get(slot).ok_or(ActionError::EmptyStockSlot)?;
                let kind = self.library.card_target(&self.card_def(card).id);
                self.validate_target(kind, target, card)?;
                Ok(self.use_stocked(slot, target))
            }
            Action::Activate {
                unit,
                source,
                ability,
                target,
            } => {
                self.validate_activation(unit, source, &ability, target)?;
                Ok(self.activate(unit, source, &ability, target))
            }
            Action::DeclareAttacks(decls) => {
                self.validate_attacks(&decls)?;
                Ok(self.declare_attacks(decls))
            }
        }
    }

    pub(crate) fn validate_play(
        &self,
        card: CardInstanceId,
        row: Option<Row>,
        target: Option<UnitId>,
    ) -> Result<(), ActionError> {
        if !self.hand.contains(&card) {
            return Err(ActionError::NotInHand);
        }
        let def = self.card_def(card);
        if def.cost > self.energy {
            return Err(ActionError::NotEnoughEnergy);
        }
        match &def.kind {
            CardKind::Creature { .. } => {
                let row = row.ok_or(ActionError::RowRequired)?;
                if self.row_count(PLAYER_SIDE, row) >= self.config.row_cap(row) {
                    return Err(ActionError::RowFull);
                }
                Ok(())
            }
            CardKind::Equipment { .. } => self.validate_target(TargetKind::AllyUnit, target, card),
            CardKind::Consumable => {
                if self.stock.len() >= self.config.stock_slots {
                    return Err(ActionError::StockFull);
                }
                Ok(())
            }
            _ => self.validate_target(self.library.card_target(&def.id), target, card),
        }
    }

    /// Checks `target` against a card's target kind, from the player's side, and asks the
    /// target's `can_be_targeted` with the player as source. Rows are ignored.
    pub(crate) fn validate_target(
        &self,
        kind: TargetKind,
        target: Option<UnitId>,
        card: CardInstanceId,
    ) -> Result<(), ActionError> {
        match self.target_on_side(kind, target, PLAYER_SIDE)? {
            Some(t) if !self.card_may_target(card, t) => Err(ActionError::InvalidTarget),
            _ => Ok(()),
        }
    }

    /// Checks `target` against a target kind, relative to `side`. Rows are ignored. Returns the
    /// target if the kind takes one.
    pub(crate) fn target_on_side(
        &self,
        kind: TargetKind,
        target: Option<UnitId>,
        side: SideId,
    ) -> Result<Option<UnitId>, ActionError> {
        let wanted = |s: SideId| match kind {
            TargetKind::AllyUnit => s == side,
            TargetKind::EnemyUnit => s != side,
            _ => true,
        };
        if matches!(kind, TargetKind::None | TargetKind::AllEnemies) {
            return Ok(None);
        }
        let target = target.ok_or(ActionError::TargetRequired)?;
        match self.unit(target) {
            Some(u) if wanted(u.side) => Ok(Some(target)),
            _ => Err(ActionError::InvalidTarget),
        }
    }

    fn play_card(
        &mut self,
        card: CardInstanceId,
        row: Option<Row>,
        target: Option<UnitId>,
    ) -> Vec<Event> {
        let def = self.card_def(card).clone();
        self.energy -= def.cost;
        self.hand.retain(|c| *c != card);
        let mut events = vec![Event::CardPlayed {
            card,
            by: PLAYER_SIDE,
        }];
        match def.kind {
            CardKind::Creature { attack, hp } => {
                let row = row.expect("validated");
                let id = self.alloc_unit_id();
                let mut unit = Unit::new(
                    id,
                    PLAYER_SIDE,
                    row,
                    def.name,
                    hp,
                    attack,
                    UnitSource::Creature(card),
                );
                unit.summoning_sick = true;
                self.units.push(unit);
                events.push(Event::Summoned { unit: id, row });
                events.extend(self.dispatch(id, "on_enter", &[], Mode::Act));
                events.extend(self.finish_batch());
            }
            CardKind::Equipment {
                attack,
                hp,
                defense,
            } => {
                let target = target.expect("validated");
                let unit = self.unit_mut(target).expect("validated");
                let _ = (attack, defense); // Layer bonuses, read from the card by `steps`.
                unit.bonus_hp += hp;
                unit.equipment.push(card);
                unit.hp = if hp > 0 {
                    unit.hp + hp as u32
                } else {
                    unit.hp.min(unit.max_hp())
                };
                events.push(Event::Equipped { card, unit: target });
                // Only the new equipment's own hooks see it enter, with the wearer as `self`.
                let mut owners = vec![HookOwner::Card(def.id.clone())];
                owners.extend(def.keywords.iter().map(|k| HookOwner::Keyword {
                    id: k.0.clone(),
                    param: k.1,
                }));
                for owner in owners {
                    events.extend(self.call_hook(&owner, target, "on_enter", &[], Mode::Act).0);
                }
                events.extend(self.finish_batch());
            }
            CardKind::Consumable => {
                self.stock.push(card);
                events.push(Event::Stocked {
                    card,
                    slot: self.stock.len() - 1,
                });
            }
            _ => {
                events.extend(self.on_play(card, target));
                self.discard.push(card);
                events.extend(self.finish_batch());
            }
        }
        events
    }

    fn use_stocked(&mut self, slot: usize, target: Option<UnitId>) -> Vec<Event> {
        let card = self.stock.remove(slot);
        let mut events = vec![Event::CardPlayed {
            card,
            by: PLAYER_SIDE,
        }];
        events.extend(self.on_play(card, target));
        self.discard.push(card);
        events.extend(self.finish_batch());
        events
    }

    /// The card script's `on_play(ctx, player, target)`, as an effect cast by the player.
    fn on_play(&mut self, card: CardInstanceId, target: Option<UnitId>) -> Vec<Event> {
        let owner = HookOwner::Card(self.card_def(card).id.clone());
        let player = self.player_id();
        self.call_hook(
            &owner,
            player,
            "on_play",
            &[Arg::opt_unit(target)],
            Mode::Act,
        )
        .0
    }

    /// The target passes the card script's `filter` (if any) and its own `can_be_targeted`,
    /// with the player as source.
    fn card_may_target(&self, card: CardInstanceId, target: UnitId) -> bool {
        let id = &self.card_def(card).id;
        let owner = HookOwner::Card(id.clone());
        let player = self.player_id();
        let filter = self
            .library
            .script(&owner.script_key())
            .and_then(|t| t.get::<Option<mlua::Function>>("filter").ok().flatten());
        if let Some(f) = filter
            && self.ask(&owner, &f, "filter", player, &[Arg::unit(target)]) != Some(true)
        {
            return false;
        }
        self.can_be_targeted(target, player, Some(id))
    }

    pub(crate) fn heal(&mut self, target: UnitId, amount: u32) -> Vec<Event> {
        let Some(unit) = self.unit_mut(target) else {
            return Vec::new();
        };
        if unit.hp == 0 {
            // A unit at 0 HP is already on its way to `finish_batch`; healing it here
            // would only delay the death, so the call is a no-op and says so.
            return vec![Event::ScriptError {
                hook: "heal".into(),
                message: format!("unit {} is at 0 HP and cannot be healed", target.0),
            }];
        }
        let healed = amount.min(unit.max_hp().saturating_sub(unit.hp));
        unit.hp += healed;
        vec![Event::Healed {
            unit: target,
            amount: healed,
        }]
    }

    /// Removes dead units (cards go to the discard) and ends the battle if it is decided.
    /// A dead player means defeat, even if the last enemy died in the same batch.
    pub(crate) fn finish_batch(&mut self) -> Vec<Event> {
        // Units at 0 HP die in id order; their `on_death` and `on_leave` run while they are still
        // on the field, and may kill more, which die in the next round of the loop.
        let mut events = Vec::new();
        let mut processed: Vec<UnitId> = Vec::new();
        loop {
            let dying: Vec<UnitId> = self
                .units
                .iter()
                .filter(|u| u.hp == 0 && !processed.contains(&u.id))
                .map(|u| u.id)
                .collect();
            if dying.is_empty() {
                break;
            }
            for id in dying {
                events.push(Event::Died { unit: id });
                processed.push(id);
                events.extend(self.dispatch(id, "on_death", &[], Mode::Act));
                events.extend(self.dispatch(id, "on_leave", &[], Mode::Act));
            }
        }
        let dead: Vec<Unit> = self
            .units
            .iter()
            .filter(|u| processed.contains(&u.id))
            .cloned()
            .collect();
        self.units.retain(|u| !processed.contains(&u.id));
        let mut player_died = false;
        for unit in dead {
            match unit.source {
                UnitSource::Player => {
                    player_died = true;
                    self.discard.extend(unit.equipment);
                }
                UnitSource::Creature(card) => {
                    self.discard.push(card);
                    self.discard.extend(unit.equipment);
                }
                UnitSource::Monster(_) => {}
            }
        }
        let outcome = if player_died {
            Some(Outcome::Defeat)
        } else if !self.units.iter().any(|u| u.side == ENEMY_SIDE) {
            Some(Outcome::Victory {
                player_hp: self.unit(self.player_id()).map_or(0, |p| p.hp),
            })
        } else {
            None
        };
        if let Some(outcome) = outcome
            && self.phase == Phase::PlayerTurn
        {
            self.phase = Phase::Finished(outcome);
            events.push(Event::BattleEnded(outcome));
        }
        events
    }
}
