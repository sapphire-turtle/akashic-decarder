//! A unit's layers and the rule queries folded through them (spec 5.5).
//!
//! Layers, in order: the unit's own card or monster script and its innate keywords; each piece
//! of equipment in attach order (its stat bonus, its script, its keywords); then temporaries
//! (tokens) in the order applied. The same keyword twice applies once: the later layer wins.

use mlua::{MultiValue, Value};

use super::ctx::{Ctx, Mode, Output};
use super::{Battle, Temporary, UnitSource};
use crate::script::CallError;
use crate::{CardKind, Event, KeywordRef, Row, Token, UnitId};

/// Hook calls nest at most this deep; deeper triggers are skipped.
pub(crate) const TRIGGER_DEPTH_LIMIT: u32 = 16;

/// One hit of an attack batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) from: UnitId,
    pub(crate) to: UnitId,
    pub(crate) amount: i64,
}

/// Whose script a hook step runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HookOwner {
    Card(String),
    Monster(String),
    Keyword { id: String, param: Option<i64> },
}

impl HookOwner {
    pub(crate) fn script_key(&self) -> String {
        match self {
            HookOwner::Card(id) => format!("cards/{id}"),
            HookOwner::Monster(id) => format!("monsters/{id}"),
            HookOwner::Keyword { id, .. } => format!("keywords/{id}"),
        }
    }
}

/// One layer step of a unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Hook(HookOwner),
    Bonus { attack: i64, defense: i64 },
}

/// An argument passed to a hook after `self` (and the keyword parameter).
#[derive(Clone, Debug)]
pub(crate) enum Arg {
    Int(i64),
    Str(String),
    Nil,
}

impl Arg {
    pub(crate) fn unit(id: UnitId) -> Arg {
        Arg::Int(id.0 as i64)
    }

    pub(crate) fn opt_unit(id: Option<UnitId>) -> Arg {
        id.map_or(Arg::Nil, Arg::unit)
    }

    fn to_value(&self, lua: &mlua::Lua) -> mlua::Result<Value> {
        Ok(match self {
            Arg::Int(n) => Value::Integer(*n),
            Arg::Str(s) => Value::String(lua.create_string(s)?),
            Arg::Nil => Value::Nil,
        })
    }
}

/// The value a rule query folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueryValue {
    Int(i64),
    Bool(bool),
}

fn keyword_steps(steps: &mut Vec<Step>, keywords: &[KeywordRef]) {
    for KeywordRef(id, param) in keywords {
        steps.push(Step::Hook(HookOwner::Keyword { id: id.clone(), param: *param }));
    }
}

fn clamp_u32(n: i64) -> u32 {
    n.clamp(0, u32::MAX as i64) as u32
}

impl Battle {
    /// The unit's layer steps, in order, with duplicate keywords removed (the later one stays).
    pub(crate) fn steps(&self, unit: UnitId) -> Vec<Step> {
        let Some(u) = self.unit(unit) else { return Vec::new() };
        let mut steps = Vec::new();
        match &u.source {
            UnitSource::Player => {}
            UnitSource::Creature(card) => {
                let def = self.card_def(*card);
                steps.push(Step::Hook(HookOwner::Card(def.id.clone())));
                keyword_steps(&mut steps, &def.keywords);
            }
            UnitSource::Monster(id) => {
                if let Some(def) = self.library.monster(id) {
                    steps.push(Step::Hook(HookOwner::Monster(id.clone())));
                    keyword_steps(&mut steps, &def.keywords);
                }
            }
        }
        for &card in &u.equipment {
            let def = self.card_def(card);
            if let CardKind::Equipment { attack, defense, .. } = def.kind {
                steps.push(Step::Bonus { attack: attack as i64, defense: defense as i64 });
            }
            steps.push(Step::Hook(HookOwner::Card(def.id.clone())));
            keyword_steps(&mut steps, &def.keywords);
        }
        for t in &u.temporaries {
            match t {
                Temporary::Token(Token::Attack(n)) => steps.push(Step::Bonus { attack: *n as i64, defense: 0 }),
                Temporary::Token(Token::Defense(n)) => steps.push(Step::Bonus { attack: 0, defense: *n as i64 }),
            }
        }
        let is_later_keyword = |later: &[Step], id: &str| {
            later.iter().any(|s| matches!(s, Step::Hook(HookOwner::Keyword { id: other, .. }) if other == id))
        };
        let mut out = Vec::with_capacity(steps.len());
        for (i, step) in steps.iter().enumerate() {
            if let Step::Hook(HookOwner::Keyword { id, .. }) = step
                && is_later_keyword(&steps[i + 1..], id)
            {
                continue;
            }
            out.push(step.clone());
        }
        out
    }

    /// The unit's keywords after deduplication, in layer order.
    pub fn keywords(&self, unit: UnitId) -> Vec<KeywordRef> {
        self.steps(unit)
            .into_iter()
            .filter_map(|s| match s {
                Step::Hook(HookOwner::Keyword { id, param }) => Some(KeywordRef(id, param)),
                _ => None,
            })
            .collect()
    }

    pub fn has_keyword(&self, unit: UnitId, id: &str) -> bool {
        self.keywords(unit).iter().any(|k| k.0 == id)
    }

    /// Folds a rule query through the unit's layers. Bonuses count for `attack` and `defense`.
    /// A hook that errors or returns the wrong type keeps the value and leaves a diagnostic.
    fn fold(&self, unit: UnitId, query: &str, args: &[Arg], mut value: QueryValue) -> QueryValue {
        for step in self.steps(unit) {
            let owner = match step {
                Step::Bonus { attack, defense } => {
                    if let QueryValue::Int(v) = &mut value {
                        match query {
                            "attack" => *v = v.saturating_add(attack),
                            "defense" => *v = v.saturating_add(defense),
                            _ => {}
                        }
                    }
                    continue;
                }
                Step::Hook(owner) => owner,
            };
            let key = owner.script_key();
            let Some(table) = self.library.script(&key) else { continue };
            let Ok(Value::Function(f)) = table.get::<Value>(query) else { continue };
            let engine = self.library.engine();
            let built = (|| -> mlua::Result<MultiValue> {
                let lua = engine.lua();
                let mut all = vec![Value::Integer(unit.0 as i64)];
                if let HookOwner::Keyword { param, .. } = &owner {
                    all.push(param.map_or(Value::Nil, Value::Integer));
                }
                for a in args {
                    all.push(a.to_value(lua)?);
                }
                all.push(match value {
                    QueryValue::Int(n) => Value::Integer(n),
                    QueryValue::Bool(b) => Value::Boolean(b),
                });
                Ok(MultiValue::from_vec(all))
            })();
            let result = match built {
                Ok(all) => engine.call_with::<_, _, Value>(&f, Ctx::read(self, owner.clone(), unit, Mode::Query), all),
                Err(e) => Err(CallError::Script(e.to_string())),
            };
            let report = |msg: String| self.library.report(format!("{key}.{query}: {msg}"));
            match (result, value) {
                (Ok(Value::Nil), _) => {}
                (Ok(Value::Integer(n)), QueryValue::Int(_)) => value = QueryValue::Int(n),
                (Ok(Value::Boolean(b)), QueryValue::Bool(_)) => value = QueryValue::Bool(b),
                (Ok(Value::Number(_)), _) => report("returned a float; numbers must be integers".into()),
                (Ok(other), QueryValue::Int(_)) => report(format!("returned a {}, expected an integer", other.type_name())),
                (Ok(other), QueryValue::Bool(_)) => report(format!("returned a {}, expected a boolean", other.type_name())),
                (Err(CallError::Script(m) | CallError::Fault(m)), _) => report(m),
            }
        }
        value
    }

    /// Calls `hook` on every step owner of `unit` that defines it, in layer order. Each call
    /// runs on its own: a script error rolls the battle back to just before that call.
    pub(crate) fn dispatch(&mut self, unit: UnitId, hook: &str, args: &[Arg], mode: Mode) -> Vec<Event> {
        self.dispatch_hits(unit, hook, args, mode).0
    }

    /// `dispatch`, also returning the hits scripts added with `ctx:add_hit`.
    pub(crate) fn dispatch_hits(&mut self, unit: UnitId, hook: &str, args: &[Arg], mode: Mode) -> (Vec<Event>, Vec<Hit>) {
        let mut events = Vec::new();
        let mut hits = Vec::new();
        let library = self.library.clone();
        for step in self.steps(unit) {
            let Step::Hook(owner) = step else { continue };
            let key = owner.script_key();
            let Some(table) = library.script(&key) else { continue };
            let Ok(Value::Function(f)) = table.get::<Value>(hook) else { continue };
            let name = format!("{key}.{hook}");
            if self.hook_depth >= TRIGGER_DEPTH_LIMIT {
                events.push(Event::TriggerSkipped { hook: name });
                continue;
            }
            let engine = library.engine();
            let built = (|| -> mlua::Result<MultiValue> {
                let lua = engine.lua();
                let mut all = vec![Value::Integer(unit.0 as i64)];
                if let HookOwner::Keyword { param, .. } = &owner {
                    all.push(param.map_or(Value::Nil, Value::Integer));
                }
                for a in args {
                    all.push(a.to_value(lua)?);
                }
                Ok(MultiValue::from_vec(all))
            })();
            let snapshot = self.clone();
            self.hook_depth += 1;
            let mut out = Output::default();
            let result = match built {
                Ok(all) => {
                    let ctx = Ctx::write(self, &mut out, owner.clone(), unit, mode);
                    engine.call_with::<_, _, ()>(&f, ctx, all)
                }
                Err(e) => Err(CallError::Script(e.to_string())),
            };
            self.hook_depth -= 1;
            match result {
                Ok(()) => {
                    events.append(&mut out.events);
                    hits.append(&mut out.hits);
                }
                // Until faults end the battle, a memory fault rolls back like a script error.
                Err(CallError::Script(message) | CallError::Fault(message)) => {
                    *self = snapshot;
                    library.report(format!("{name}: {message}"));
                    events.push(Event::ScriptError { hook: name, message });
                }
            }
        }
        (events, hits)
    }

    fn fold_int(&self, unit: UnitId, query: &str, args: &[Arg], base: i64) -> i64 {
        match self.fold(unit, query, args, QueryValue::Int(base)) {
            QueryValue::Int(n) => n,
            QueryValue::Bool(_) => base,
        }
    }

    fn fold_bool(&self, unit: UnitId, query: &str, args: &[Arg], base: bool) -> bool {
        match self.fold(unit, query, args, QueryValue::Bool(base)) {
            QueryValue::Bool(b) => b,
            QueryValue::Int(_) => base,
        }
    }

    /// Alive, not summoning-sick, not tapped, and whatever its layers say (base: front row).
    pub fn can_attack(&self, unit: UnitId) -> bool {
        let Some(u) = self.unit(unit) else { return false };
        let base = u.hp > 0 && !u.summoning_sick && !u.tapped && u.row == Row::Front;
        self.fold_bool(unit, "can_attack", &[], base)
    }

    /// Whether the attacker's attack can reach the target. Base: the target is in the front
    /// row, or its side's front row is empty.
    pub fn can_reach(&self, attacker: UnitId, target: UnitId) -> bool {
        let Some(t) = self.unit(target) else { return false };
        let base = t.row == Row::Front || !self.units.iter().any(|u| u.side == t.side && u.row == Row::Front);
        self.fold_bool(attacker, "can_reach", &[Arg::unit(target)], base)
    }

    /// Whether `source` (with `card` when a card is the effect) may target this unit.
    pub fn can_be_targeted(&self, target: UnitId, source: UnitId, card: Option<&str>) -> bool {
        if self.unit(target).is_none() {
            return false;
        }
        let card = card.map_or(Arg::Nil, |c| Arg::Str(c.to_string()));
        self.fold_bool(target, "can_be_targeted", &[Arg::unit(source), card], true)
    }

    /// Printed attack, then each layer.
    pub fn attack(&self, unit: UnitId) -> u32 {
        let Some(u) = self.unit(unit) else { return 0 };
        clamp_u32(self.attack_from(unit, u.base_attack as i64))
    }

    /// The `attack` query from a given base (a monster's attack intent, say). Unclamped.
    pub(crate) fn attack_from(&self, unit: UnitId, base: i64) -> i64 {
        self.fold_int(unit, "attack", &[], base)
    }

    pub fn defense(&self, unit: UnitId) -> u32 {
        clamp_u32(self.fold_int(unit, "defense", &[], 0))
    }

    /// Damage `source` deals before the target's own layers; `target` is `None` for a preview.
    pub(crate) fn damage_dealt(&self, source: UnitId, target: Option<UnitId>, amount: i64) -> i64 {
        self.fold_int(source, "damage_dealt", &[Arg::opt_unit(target)], amount)
    }

    /// Damage the target takes. Base: the amount minus its defense, at least 0.
    pub(crate) fn damage_taken(&self, target: UnitId, source: UnitId, amount: i64) -> i64 {
        let base = amount.saturating_sub(self.defense(target) as i64).max(0);
        self.fold_int(target, "damage_taken", &[Arg::unit(source)], base)
    }

    pub(crate) fn upkeep_of(&self, unit: UnitId) -> u32 {
        clamp_u32(self.fold_int(unit, "upkeep", &[], 0))
    }
}
