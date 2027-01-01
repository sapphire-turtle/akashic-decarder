//! End of the player's turn, the monsters' turn, and the start of the next player turn.

use mlua::Value;

use super::ctx::Mode;
use super::hooks::{Arg, Hit, HookOwner};
use super::{Battle, Phase, Temporary, UnitSource};
use crate::{
    AttackTargetRule, ENEMY_SIDE, Event, Intent, IntentTarget, PLAYER_SIDE, TargetKind, Token,
    UnitId,
};

/// Largest amount a `next_intent` table may name.
const MAX_INTENT_AMOUNT: i64 = 1_000_000;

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
        // Intents are chosen for the coming turn, so `ctx:turn()` reads that turn.
        self.turn += 1;
        events.extend(self.advance_intents());
        if self.phase != Phase::PlayerTurn {
            return events;
        }

        for u in self.units.iter_mut().filter(|u| u.side == PLAYER_SIDE) {
            u.summoning_sick = false;
            u.tapped = false;
        }
        events.extend(self.start_player_turn());
        events
    }

    pub(crate) fn monster_ids(&self) -> Vec<UnitId> {
        self.units
            .iter()
            .filter(|u| u.side == ENEMY_SIDE)
            .map(|u| u.id)
            .collect()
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
        let intents: Vec<(UnitId, Intent)> = monsters
            .iter()
            .filter_map(|&m| self.intent(m).map(|i| (m, i.clone())))
            .collect();

        for (monster, intent) in &intents {
            match intent {
                Intent::AddToken { token, to } => {
                    let targets = match to {
                        IntentTarget::SelfUnit => vec![*monster],
                        IntentTarget::AllAllies => self.monster_ids(),
                    };
                    for t in targets {
                        let Some(unit) = self.unit_mut(t) else {
                            continue;
                        };
                        unit.temporaries.push(Temporary::Token(*token));
                        events.push(Event::TokenAdded {
                            unit: t,
                            token: *token,
                        });
                    }
                }
                Intent::Ability { ability, target } => {
                    events.extend(self.run_monster_ability(*monster, ability, *target));
                    if self.phase != Phase::PlayerTurn {
                        return events;
                    }
                }
                Intent::Attack { .. } => {}
            }
        }

        let hits: Vec<Hit> = intents
            .iter()
            .filter_map(|(monster, intent)| {
                let (monster, &Intent::Attack { damage }) = (*monster, intent) else {
                    return None;
                };
                let target = self.monster_target(monster)?;
                Some(Hit {
                    from: monster,
                    to: target,
                    amount: self.attack_from(monster, damage as i64),
                })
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
        let &Intent::Attack { damage } = self.intent(monster)? else {
            return None;
        };
        let amount = self.damage_dealt(monster, None, self.attack_from(monster, damage as i64));
        Some(amount.clamp(0, u32::MAX as i64) as u32)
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

    /// Every surviving monster chooses its next intent and telegraphs it.
    fn advance_intents(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for m in self.monster_ids() {
            if self.unit(m).is_some() {
                events.extend(self.choose_intent(m, false));
            }
            if self.phase != Phase::PlayerTurn {
                break;
            }
        }
        events
    }

    /// Sets a monster's next intent: from its `next_intent` script in choose mode, or else
    /// the next entry of its intent list (the first one when `first`). An invalid result is a
    /// script error and the monster idles.
    pub(crate) fn choose_intent(&mut self, monster: UnitId, first: bool) -> Vec<Event> {
        let UnitSource::Monster(id) = self.unit(monster).expect("present").source.clone() else {
            return Vec::new();
        };
        let owner = HookOwner::Monster(id.clone());
        let key = owner.script_key();
        let script = self.library.script(&key).and_then(|t| {
            t.get::<Option<mlua::Function>>("next_intent")
                .ok()
                .flatten()
        });
        let (mut events, intent) = match script {
            Some(f) => {
                let name = format!("{key}.next_intent");
                let (mut events, _, value) =
                    self.call_function_with::<Value>(&owner, monster, &f, &name, &[], Mode::Choose);
                let intent = match value.map(|v| self.parse_intent(monster, &id, &v)) {
                    Some(Ok(intent)) => intent,
                    Some(Err(message)) => {
                        self.library.report(format!("{name}: {message}"));
                        events.push(Event::ScriptError {
                            hook: name,
                            message,
                        });
                        None
                    }
                    None => None,
                };
                (events, intent)
            }
            None => {
                let list = self
                    .library
                    .monster(&id)
                    .map(|d| d.intents.clone())
                    .unwrap_or_default();
                let unit = self.unit_mut(monster).expect("present");
                if !first && !list.is_empty() {
                    unit.intent_cycle = (unit.intent_cycle + 1) % list.len();
                }
                (Vec::new(), list.get(unit.intent_cycle).cloned())
            }
        };
        if let Some(unit) = self.unit_mut(monster) {
            unit.intent = intent.clone();
        }
        if let Some(intent) = intent {
            events.push(Event::IntentTelegraphed {
                unit: monster,
                intent,
            });
        }
        events
    }

    /// Reads a `next_intent` result: `{attack = n}`, `{token = "attack"|"defense", amount = n,
    /// to = "self"|"all_allies"}` or `{ability = id, target = unit_or_nil}`.
    /// `Ok(None)` when the target is valid data but cannot be targeted now (its
    /// `can_be_targeted` or the ability's `filter` says no): the monster idles without an error.
    fn parse_intent(
        &self,
        monster: UnitId,
        id: &str,
        value: &Value,
    ) -> Result<Option<Intent>, String> {
        let Value::Table(t) = value else {
            return Err(format!(
                "next_intent returned a {}, expected a table",
                value.type_name()
            ));
        };
        let fields = self.library.engine().fields(t)?;
        let get = |k: &str| fields.iter().find(|(name, _)| name == k).map(|(_, v)| v);
        let allow = |keys: &[&str]| match fields.iter().find(|(k, _)| !keys.contains(&k.as_str())) {
            Some((k, _)) => Err(format!("unexpected intent field {k}")),
            None => Ok(()),
        };
        let int = |k: &str, lo: i64| match get(k) {
            Some(Value::Integer(n)) if (lo..=MAX_INTENT_AMOUNT).contains(n) => Ok(*n),
            Some(Value::Integer(n)) => Err(format!(
                "{k} must be in {lo}..={MAX_INTENT_AMOUNT}, not {n}"
            )),
            Some(other) => Err(format!(
                "{k} must be an integer, not a {}",
                other.type_name()
            )),
            None => Err(format!("intent needs {k}")),
        };
        let string = |k: &str| match get(k) {
            Some(Value::String(s)) => Ok(s.to_string_lossy()),
            Some(other) => Err(format!("{k} must be a string, not a {}", other.type_name())),
            None => Err(format!("intent needs {k}")),
        };
        if get("attack").is_some() {
            allow(&["attack"])?;
            return Ok(Some(Intent::Attack {
                damage: int("attack", 0)? as u32,
            }));
        }
        if get("token").is_some() {
            allow(&["token", "amount", "to"])?;
            let token = match string("token")?.as_str() {
                "attack" => Token::Attack(int("amount", -MAX_INTENT_AMOUNT)? as i32),
                "defense" => Token::Defense(int("amount", 0)? as u32),
                other => {
                    return Err(format!(
                        "token must be \"attack\" or \"defense\", not \"{other}\""
                    ));
                }
            };
            let to = match string("to")?.as_str() {
                "self" => IntentTarget::SelfUnit,
                "all_allies" => IntentTarget::AllAllies,
                other => {
                    return Err(format!(
                        "to must be \"self\" or \"all_allies\", not \"{other}\""
                    ));
                }
            };
            return Ok(Some(Intent::AddToken { token, to }));
        }
        if get("ability").is_some() {
            allow(&["ability", "target"])?;
            let ability = string("ability")?;
            let kind = self
                .library
                .abilities(&format!("monsters/{id}"))
                .iter()
                .find(|a| a.id == ability)
                .map(|a| a.target)
                .ok_or_else(|| format!("monster has no ability \"{ability}\""))?;
            let target = match get("target") {
                None | Some(Value::Nil) => None,
                Some(Value::Integer(n)) if *n >= 0 && *n <= u32::MAX as i64 => {
                    Some(UnitId(*n as u32))
                }
                Some(other) => {
                    return Err(format!(
                        "target must be a unit, not {}",
                        other.to_string().unwrap_or_default()
                    ));
                }
            };
            let side = self.unit(monster).expect("present").side;
            let needs = matches!(
                kind,
                TargetKind::AllyUnit | TargetKind::EnemyUnit | TargetKind::AnyUnit
            );
            if needs != target.is_some() || self.target_on_side(kind, target, side).is_err() {
                return Err(format!("ability \"{ability}\" cannot target {target:?}"));
            }
            if let Some(t) = target
                && !self.ability_may_target(monster, None, &ability, t)
            {
                return Ok(None);
            }
            return Ok(Some(Intent::Ability { ability, target }));
        }
        Err("intent needs attack, token or ability".into())
    }

    /// An ability intent: runs the ability (no cost, no tap) unless its target is gone.
    fn run_monster_ability(
        &mut self,
        monster: UnitId,
        ability: &str,
        target: Option<UnitId>,
    ) -> Vec<Event> {
        if self.unit(monster).is_none()
            || target.is_some_and(|t| {
                self.unit(t).is_none() || !self.ability_may_target(monster, None, ability, t)
            })
        {
            return Vec::new();
        }
        let UnitSource::Monster(id) = self.unit(monster).expect("present").source.clone() else {
            return Vec::new();
        };
        let owner = HookOwner::Monster(id);
        let Some(run) = self.ability_function(&owner, ability, "run") else {
            return Vec::new();
        };
        let name = format!("{}.abilities.{ability}.run", owner.script_key());
        let mut events = self
            .call_function(
                &owner,
                monster,
                &run,
                &name,
                &[Arg::opt_unit(target)],
                Mode::Act,
            )
            .0;
        events.extend(self.finish_batch());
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
