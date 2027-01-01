//! The card phase: playing cards from hand and using stocked consumables.

use super::{Battle, Outcome, Phase, Unit, UnitSource};
use crate::{
    Action, ActionError, CardInstanceId, CardKind, ENEMY_SIDE, Effect, Event, PLAYER_SIDE, Row,
    SideId, TargetKind, UnitId,
};

impl Battle {
    /// Applies an action. On error nothing changes.
    pub fn apply(&mut self, action: Action) -> Result<Vec<Event>, ActionError> {
        if matches!(self.phase, Phase::Finished(_)) {
            return Err(ActionError::BattleOver);
        }
        match action {
            Action::PlayCard { card, row, target } => {
                self.validate_play(card, row, target)?;
                Ok(self.play_card(card, row, target))
            }
            Action::UseStocked { slot, target } => {
                let card = *self.stock.get(slot).ok_or(ActionError::EmptyStockSlot)?;
                let (kind, _) = self
                    .card_def(card)
                    .kind
                    .effects()
                    .expect("stock holds consumables");
                self.validate_target(kind, target)?;
                Ok(self.use_stocked(slot, target))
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
            CardKind::Equipment { .. } => self.validate_target(TargetKind::AllyUnit, target),
            CardKind::Consumable { .. } => {
                if self.stock.len() >= self.config.stock_slots {
                    return Err(ActionError::StockFull);
                }
                Ok(())
            }
            kind => {
                let (target_kind, _) = kind.effects().expect("one-shots have effects");
                self.validate_target(target_kind, target)
            }
        }
    }

    /// Checks `target` against a card's target kind, from the player's side. Rows are ignored.
    pub(crate) fn validate_target(
        &self,
        kind: TargetKind,
        target: Option<UnitId>,
    ) -> Result<(), ActionError> {
        let wanted: fn(SideId) -> bool = match kind {
            TargetKind::None | TargetKind::AllEnemies => return Ok(()),
            TargetKind::AllyUnit => |s| s == PLAYER_SIDE,
            TargetKind::EnemyUnit => |s| s != PLAYER_SIDE,
            TargetKind::AnyUnit => |_| true,
        };
        let target = target.ok_or(ActionError::TargetRequired)?;
        match self.unit(target) {
            Some(u) if wanted(u.side) => Ok(()),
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
            CardKind::Creature {
                attack,
                hp,
                keywords,
                ..
            } => {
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
                unit.keywords = keywords;
                unit.summoning_sick = true;
                self.units.push(unit);
                events.push(Event::Summoned { unit: id, row });
            }
            CardKind::Equipment {
                attack,
                hp,
                defense,
                keywords,
            } => {
                let target = target.expect("validated");
                let unit = self.unit_mut(target).expect("validated");
                unit.bonus_attack += attack;
                unit.bonus_hp += hp;
                unit.bonus_defense += defense;
                unit.keywords.extend(keywords);
                unit.equipment.push(card);
                unit.hp = if hp > 0 {
                    unit.hp + hp as u32
                } else {
                    unit.hp.min(unit.max_hp())
                };
                events.push(Event::Equipped { card, unit: target });
            }
            CardKind::Consumable { .. } => {
                self.stock.push(card);
                events.push(Event::Stocked {
                    card,
                    slot: self.stock.len() - 1,
                });
            }
            kind => {
                let (target_kind, effects) = kind.effects().expect("one-shots have effects");
                let effects = effects.to_vec();
                events.extend(self.apply_effects(target_kind, target, &effects));
                self.discard.push(card);
                events.extend(self.finish_batch());
            }
        }
        events
    }

    fn use_stocked(&mut self, slot: usize, target: Option<UnitId>) -> Vec<Event> {
        let card = self.stock.remove(slot);
        let (target_kind, effects) = self.card_def(card).kind.effects().expect("consumable");
        let effects = effects.to_vec();
        let mut events = vec![Event::CardPlayed {
            card,
            by: PLAYER_SIDE,
        }];
        events.extend(self.apply_effects(target_kind, target, &effects));
        self.discard.push(card);
        events.extend(self.finish_batch());
        events
    }

    fn apply_effects(
        &mut self,
        kind: TargetKind,
        target: Option<UnitId>,
        effects: &[Effect],
    ) -> Vec<Event> {
        let targets: Vec<UnitId> = match kind {
            TargetKind::None => vec![self.player_id()],
            TargetKind::AllEnemies => self
                .units
                .iter()
                .filter(|u| u.side == ENEMY_SIDE)
                .map(|u| u.id)
                .collect(),
            _ => vec![target.expect("validated")],
        };
        let mut events = Vec::new();
        for effect in effects {
            match *effect {
                Effect::Damage(n) => {
                    for &t in &targets {
                        events.extend(self.deal_damage(t, n));
                    }
                }
                Effect::Heal(n) => {
                    for &t in &targets {
                        events.extend(self.heal(t, n));
                    }
                }
                Effect::HealPlayer(n) => events.extend(self.heal(self.player_id(), n)),
                Effect::AddToken(token) => {
                    for &t in &targets {
                        if let Some(u) = self.unit_mut(t) {
                            u.tokens.push(token);
                            events.push(Event::TokenAdded { unit: t, token });
                        }
                    }
                }
                Effect::Draw(n) => events.extend(self.draw(n as usize)),
                Effect::GainEnergy(n) => {
                    self.energy += n;
                    events.push(Event::EnergyGained(n));
                }
            }
        }
        events
    }

    /// Deals damage reduced by the target's defense. Dead units stay until `finish_batch`.
    pub(crate) fn deal_damage(&mut self, target: UnitId, amount: u32) -> Vec<Event> {
        let Some(unit) = self.unit_mut(target) else {
            return Vec::new();
        };
        let dealt = amount.saturating_sub(unit.defense()).min(unit.hp);
        unit.hp -= dealt;
        vec![Event::Damaged {
            unit: target,
            amount: dealt,
        }]
    }

    fn heal(&mut self, target: UnitId, amount: u32) -> Vec<Event> {
        let Some(unit) = self.unit_mut(target) else {
            return Vec::new();
        };
        if unit.hp == 0 {
            return Vec::new();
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
        let mut events = Vec::new();
        let dead: Vec<Unit> = self.units.iter().filter(|u| u.hp == 0).cloned().collect();
        self.units.retain(|u| u.hp > 0);
        let mut player_died = false;
        for unit in dead {
            events.push(Event::Died { unit: unit.id });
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
        if let Some(outcome) = outcome {
            self.phase = Phase::Finished(outcome);
            events.push(Event::BattleEnded(outcome));
        }
        events
    }
}
