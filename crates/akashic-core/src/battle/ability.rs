//! Activated abilities (spec 5.6): listed from a unit's own script and its equipment, used in
//! the card phase, and tapping the unit.

use mlua::{Function, Table};

use super::ctx::Mode;
use super::hooks::{Arg, HookOwner};
use super::{Battle, UnitSource};
use crate::{ActionError, CardInstanceId, Event, PLAYER_SIDE, TargetKind, UnitId};

/// One ability a unit can use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbilityInfo {
    pub unit: UnitId,
    /// The equipment card it comes from; `None` for the unit's own card or monster script.
    pub source: Option<CardInstanceId>,
    pub id: String,
    /// Its name from the human text.
    pub name: String,
    pub target: TargetKind,
    pub energy: u32,
}

impl Battle {
    /// The script owner and the card or monster id behind an ability source of `unit`.
    fn ability_owner(&self, unit: UnitId, source: Option<CardInstanceId>) -> Option<HookOwner> {
        let u = self.unit(unit)?;
        match source {
            Some(card) => u
                .equipment
                .contains(&card)
                .then(|| HookOwner::Card(self.card_def(card).id.clone())),
            None => match &u.source {
                UnitSource::Creature(card) => {
                    Some(HookOwner::Card(self.card_def(*card).id.clone()))
                }
                UnitSource::Monster(id) => Some(HookOwner::Monster(id.clone())),
                UnitSource::Player => None,
            },
        }
    }

    /// The unit's abilities: its own first, then each piece of equipment in attach order;
    /// ids ascending within each.
    pub fn abilities(&self, unit: UnitId) -> Vec<AbilityInfo> {
        let Some(u) = self.unit(unit) else {
            return Vec::new();
        };
        let sources = std::iter::once(None).chain(u.equipment.iter().copied().map(Some));
        let mut out = Vec::new();
        for source in sources {
            let Some(owner) = self.ability_owner(unit, source) else {
                continue;
            };
            let text = match &owner {
                HookOwner::Card(id) => self.library.card(id).map(|c| &c.text),
                HookOwner::Monster(id) => self.library.monster(id).map(|m| &m.text),
                HookOwner::Keyword { .. } => None,
            };
            for a in self.library.abilities(&owner.script_key()) {
                let name = text
                    .and_then(|t| t.abilities.get(&a.id))
                    .map_or(a.id.clone(), |t| t.name.clone());
                out.push(AbilityInfo {
                    unit,
                    source,
                    id: a.id.clone(),
                    name,
                    target: a.target,
                    energy: a.energy,
                });
            }
        }
        out
    }

    fn ability(
        &self,
        unit: UnitId,
        source: Option<CardInstanceId>,
        ability: &str,
    ) -> Option<AbilityInfo> {
        self.abilities(unit)
            .into_iter()
            .find(|a| a.source == source && a.id == ability)
    }

    /// One field of an ability's script table (`run`, `filter`).
    pub(crate) fn ability_function(
        &self,
        owner: &HookOwner,
        ability: &str,
        field: &str,
    ) -> Option<Function> {
        let table = self.library.script(&owner.script_key())?;
        let abilities: Table = table.get("abilities").ok()?;
        let a: Table = abilities.get(ability).ok()?;
        a.get::<Option<Function>>(field).ok().flatten()
    }

    /// Base: a player-side unit that is not summoning-sick or tapped, with the energy to pay.
    /// Then the unit's `can_activate(ability_id)` layers.
    pub fn can_activate(
        &self,
        unit: UnitId,
        source: Option<CardInstanceId>,
        ability: &str,
    ) -> bool {
        let (Some(u), Some(a)) = (self.unit(unit), self.ability(unit, source, ability)) else {
            return false;
        };
        let base = u.side == PLAYER_SIDE
            && u.hp > 0
            && !u.summoning_sick
            && !u.tapped
            && self.energy >= a.energy;
        self.fold_can_activate(unit, ability, base)
    }

    /// The ability's target passes its `filter` and the target's `can_be_targeted`, with the
    /// unit as source and the ability's card or monster id.
    pub(crate) fn ability_may_target(
        &self,
        unit: UnitId,
        source: Option<CardInstanceId>,
        ability: &str,
        target: UnitId,
    ) -> bool {
        let Some(owner) = self.ability_owner(unit, source) else {
            return false;
        };
        if let Some(f) = self.ability_function(&owner, ability, "filter")
            && self.ask(
                &owner,
                &f,
                &format!("abilities.{ability}.filter"),
                unit,
                &[Arg::unit(target)],
            ) != Some(true)
        {
            return false;
        }
        let id = match &owner {
            HookOwner::Card(id) | HookOwner::Monster(id) => id.clone(),
            HookOwner::Keyword { id, .. } => id.clone(),
        };
        self.can_be_targeted(target, unit, Some(&id))
    }

    pub(crate) fn validate_activation(
        &self,
        unit: UnitId,
        source: Option<CardInstanceId>,
        ability: &str,
        target: Option<UnitId>,
    ) -> Result<(), ActionError> {
        let a = self
            .ability(unit, source, ability)
            .ok_or(ActionError::UnknownAbility)?;
        if !self.can_activate(unit, source, ability) {
            return Err(ActionError::CannotActivate);
        }
        let side = self.unit(unit).expect("has an ability").side;
        match self.target_on_side(a.target, target, side)? {
            Some(t) if !self.ability_may_target(unit, source, ability, t) => {
                Err(ActionError::InvalidTarget)
            }
            _ => Ok(()),
        }
    }

    /// Pays the cost, taps the unit, then runs the ability as an effect of the unit.
    pub(crate) fn activate(
        &mut self,
        unit: UnitId,
        source: Option<CardInstanceId>,
        ability: &str,
        target: Option<UnitId>,
    ) -> Vec<Event> {
        let info = self.ability(unit, source, ability).expect("validated");
        let owner = self.ability_owner(unit, source).expect("validated");
        self.energy -= info.energy;
        self.unit_mut(unit).expect("validated").tapped = true;
        let mut events = vec![Event::Activated {
            unit,
            ability: ability.to_string(),
        }];
        if let Some(run) = self.ability_function(&owner, ability, "run") {
            let name = format!("{}.abilities.{ability}.run", owner.script_key());
            events.extend(
                self.call_function(
                    &owner,
                    unit,
                    &run,
                    &name,
                    &[Arg::opt_unit(target)],
                    Mode::Act,
                )
                .0,
            );
        }
        events.extend(self.finish_batch());
        events
    }

    /// Every activation `apply` would accept now: units by id, own abilities then equipment,
    /// ids ascending, target `None` then units by id.
    pub(crate) fn legal_activations(&self) -> Vec<crate::Action> {
        let targets: Vec<Option<UnitId>> = std::iter::once(None)
            .chain(self.units().map(|u| Some(u.id)))
            .collect();
        let mut out = Vec::new();
        for u in self.units().filter(|u| u.side == PLAYER_SIDE) {
            for a in self.abilities(u.id) {
                let needs_target = matches!(
                    a.target,
                    TargetKind::AllyUnit | TargetKind::EnemyUnit | TargetKind::AnyUnit
                );
                for &target in &targets {
                    if needs_target == target.is_some()
                        && self
                            .validate_activation(u.id, a.source, &a.id, target)
                            .is_ok()
                    {
                        out.push(crate::Action::Activate {
                            unit: u.id,
                            source: a.source,
                            ability: a.id.clone(),
                            target,
                        });
                    }
                }
            }
        }
        out
    }
}
