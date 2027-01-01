//! `ctx`, the only way scripts reach the battle (spec 5.9). What a call may do depends on its
//! mode: queries only read; choosing reads and draws random numbers; attack resolution may
//! add hits; effects may change the battle.

use mlua::{UserData, UserDataMethods, Value};
use rand::RngExt;

use super::hooks::{Hit, HookOwner};
use super::{Battle, Status, Temporary};
use crate::{Event, Row, Token, UnitId};

/// Largest amount a script may pass to the engine.
pub(crate) const MAX_AMOUNT: i64 = 1_000_000;
/// Longest key `ctx:set` accepts, in bytes.
const MAX_MEMORY_KEY: usize = 64;
/// Most keys one script may keep for one unit.
const MAX_MEMORY_ENTRIES: usize = 64;

/// What a hook call produced besides its changes to the battle.
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub(crate) events: Vec<Event>,
    pub(crate) hits: Vec<Hit>,
}

/// An integer amount from a script, within `lo..=hi`. Floats and other types are errors.
pub(crate) fn amount(v: &Value, lo: i64, hi: i64) -> mlua::Result<i64> {
    match v {
        Value::Integer(n) if (lo..=hi).contains(n) => Ok(*n),
        Value::Integer(n) => Err(mlua::Error::runtime(format!(
            "amount {n} is outside {lo}..={hi}"
        ))),
        Value::Number(_) => Err(mlua::Error::runtime("amounts must be integers, not floats")),
        other => Err(mlua::Error::runtime(format!(
            "amounts must be integers, not a {}",
            other.type_name()
        ))),
    }
}

/// What a script call is allowed to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A rule query or a filter: reads only.
    Query,
    /// Choosing an intent: reads, randomness and memory.
    Choose,
    /// Inside attack resolution: reads, randomness, memory, and `add_hit`.
    Attack,
    /// An effect: may change the battle.
    Act,
}

enum Access<'a> {
    Read(&'a Battle),
    Write(&'a mut Battle, &'a mut Output),
}

/// The `ctx` userdata of one hook call.
pub(crate) struct Ctx<'a> {
    access: Access<'a>,
    owner: HookOwner,
    /// The unit the hook runs for: the source of what it does.
    self_unit: UnitId,
    mode: Mode,
}

impl<'a> Ctx<'a> {
    pub(crate) fn read(
        battle: &'a Battle,
        owner: HookOwner,
        self_unit: UnitId,
        mode: Mode,
    ) -> Ctx<'a> {
        Ctx {
            access: Access::Read(battle),
            owner,
            self_unit,
            mode,
        }
    }

    pub(crate) fn write(
        battle: &'a mut Battle,
        out: &'a mut Output,
        owner: HookOwner,
        self_unit: UnitId,
        mode: Mode,
    ) -> Ctx<'a> {
        Ctx {
            access: Access::Write(battle, out),
            owner,
            self_unit,
            mode,
        }
    }

    fn battle(&self) -> &Battle {
        match &self.access {
            Access::Read(b) => b,
            Access::Write(b, _) => b,
        }
    }

    /// A unit id from a script; a unit that is not on the field is a script error.
    fn unit(&self, id: i64) -> mlua::Result<UnitId> {
        u32::try_from(id)
            .ok()
            .map(UnitId)
            .filter(|u| self.battle().unit(*u).is_some())
            .ok_or_else(|| mlua::Error::runtime(format!("no unit U{id} on the field")))
    }

    fn side_units(&self, unit: i64, same: bool) -> mlua::Result<Vec<i64>> {
        let id = self.unit(unit)?;
        let b = self.battle();
        let side = b.unit(id).expect("checked").side;
        Ok(b.units
            .iter()
            .filter(|u| u.hp > 0 && (u.side == side) == same)
            .map(|u| u.id.0 as i64)
            .collect())
    }

    fn forbidden(&self, name: &str) -> mlua::Error {
        mlua::Error::runtime(match self.mode {
            Mode::Query => format!("ctx:{name} is not allowed in a rule query"),
            Mode::Choose => format!("ctx:{name} is not allowed while choosing"),
            Mode::Attack => "only add_hit is allowed during attack resolution".to_string(),
            Mode::Act => format!("ctx:{name} is not allowed here"),
        })
    }

    /// The battle and the output, for a method allowed in `modes`.
    fn writable(&mut self, name: &str, modes: &[Mode]) -> mlua::Result<(&mut Battle, &mut Output)> {
        if !modes.contains(&self.mode) {
            return Err(self.forbidden(name));
        }
        match &mut self.access {
            // A fault ends the battle: nothing more may change it, so the calling hook unwinds.
            Access::Write(b, _) if b.fault.get().is_some() => {
                Err(mlua::Error::runtime("the battle ended with a script fault"))
            }
            Access::Write(b, out) => Ok((b, out)),
            Access::Read(_) => Err(mlua::Error::runtime(format!(
                "ctx:{name} may not change the battle here"
            ))),
        }
    }

    /// The battle and the output, for an effect (`Mode::Act` only).
    fn act(&mut self, name: &str) -> mlua::Result<(&mut Battle, &mut Output)> {
        self.writable(name, &[Mode::Act])
    }

    fn memory_key(&self, unit: UnitId, key: String) -> (UnitId, String, String) {
        (unit, self.owner.script_key(), key)
    }
}

impl UserData for Ctx<'_> {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        // Reading, in every mode.
        m.add_method("player", |_, this, ()| {
            Ok(this.battle().player_id().0 as i64)
        });
        m.add_method("allies", |_, this, unit: i64| this.side_units(unit, true));
        m.add_method("enemies", |_, this, unit: i64| this.side_units(unit, false));
        m.add_method("row", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            Ok(match this.battle().unit(id).expect("checked").row {
                Row::Front => "front",
                Row::Back => "back",
            })
        });
        m.add_method("hp", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            Ok(this.battle().unit(id).expect("checked").hp as i64)
        });
        m.add_method("max_hp", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            Ok(this.battle().unit(id).expect("checked").max_hp() as i64)
        });
        m.add_method("attack", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            Ok(this.battle().attack(id) as i64)
        });
        m.add_method("defense", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            Ok(this.battle().defense(id) as i64)
        });
        m.add_method("has_keyword", |_, this, (unit, keyword): (i64, String)| {
            let id = this.unit(unit)?;
            Ok(this.battle().has_keyword(id, &keyword))
        });
        m.add_method("is_ready", |_, this, unit: i64| {
            let id = this.unit(unit)?;
            let u = this.battle().unit(id).expect("checked");
            Ok(u.hp > 0 && !u.summoning_sick && !u.tapped)
        });
        m.add_method("energy", |_, this, ()| Ok(this.battle().energy as i64));
        m.add_method("hand_size", |_, this, ()| {
            Ok(this.battle().hand.len() as i64)
        });
        m.add_method("turn", |_, this, ()| Ok(this.battle().turn as i64));
        m.add_method("get", |_, this, (unit, key): (i64, String)| {
            let id = this.unit(unit)?;
            let key = this.memory_key(id, key);
            Ok(this.battle().memory.get(&key).copied().unwrap_or(0))
        });

        // Randomness and memory: when choosing, attacking or acting.
        const NOT_QUERY: [Mode; 3] = [Mode::Choose, Mode::Attack, Mode::Act];
        m.add_method_mut("random", |_, this, n: Value| {
            let (b, _) = this.writable("random", &NOT_QUERY)?;
            let n = amount(&n, 1, MAX_AMOUNT)?;
            Ok(b.rng.random_range(1..=n))
        });
        m.add_method_mut(
            "set",
            |_, this, (unit, key, value): (i64, String, Value)| {
                let id = this.unit(unit)?;
                let value = amount(&value, i64::MIN, i64::MAX)?;
                if key.len() > MAX_MEMORY_KEY {
                    return Err(mlua::Error::runtime(format!(
                        "memory keys are at most {MAX_MEMORY_KEY} bytes"
                    )));
                }
                let key = this.memory_key(id, key);
                let (b, _) = this.writable("set", &NOT_QUERY)?;
                let entries = b
                    .memory
                    .keys()
                    .filter(|k| k.0 == key.0 && k.1 == key.1)
                    .count();
                if !b.memory.contains_key(&key) && entries >= MAX_MEMORY_ENTRIES {
                    return Err(mlua::Error::runtime(format!(
                        "a script keeps at most {MAX_MEMORY_ENTRIES} memory entries per unit"
                    )));
                }
                b.memory.insert(key, value);
                Ok(())
            },
        );

        // Attack resolution only.
        m.add_method_mut("add_hit", |_, this, (from, to, n): (i64, i64, Value)| {
            if this.mode != Mode::Attack {
                return Err(mlua::Error::runtime(
                    "add_hit is only allowed during attack resolution",
                ));
            }
            let (from, to) = (this.unit(from)?, this.unit(to)?);
            let amount = amount(&n, 0, MAX_AMOUNT)?;
            let (_, out) = this.writable("add_hit", &[Mode::Attack])?;
            out.hits.push(Hit { from, to, amount });
            Ok(())
        });

        // Effects.
        m.add_method_mut("damage", |_, this, (unit, n): (i64, Value)| {
            let target = this.unit(unit)?;
            let n = amount(&n, 0, MAX_AMOUNT)?;
            let source = this.self_unit;
            let (b, out) = this.act("damage")?;
            out.events.extend(b.script_damage(source, target, n));
            Ok(())
        });
        m.add_method_mut("heal", |_, this, (unit, n): (i64, Value)| {
            let target = this.unit(unit)?;
            let n = amount(&n, 0, MAX_AMOUNT)?;
            let (b, out) = this.act("heal")?;
            out.events.extend(b.heal(target, n as u32));
            Ok(())
        });
        m.add_method_mut(
            "add_token",
            |_, this, (unit, kind, n): (i64, String, Value)| {
                let target = this.unit(unit)?;
                let token = match kind.as_str() {
                    "attack" => Token::Attack(amount(&n, -MAX_AMOUNT, MAX_AMOUNT)? as i32),
                    "defense" => Token::Defense(amount(&n, 0, MAX_AMOUNT)? as u32),
                    other => {
                        return Err(mlua::Error::runtime(format!(
                            "unknown token \"{other}\"; use \"attack\" or \"defense\""
                        )));
                    }
                };
                let (b, out) = this.act("add_token")?;
                b.unit_mut(target)
                    .expect("checked")
                    .temporaries
                    .push(Temporary::Token(token));
                out.events.push(Event::TokenAdded {
                    unit: target,
                    token,
                });
                Ok(())
            },
        );
        m.add_method_mut(
            "add_status",
            |_, this, (unit, keyword, n, opts): (i64, String, Value, Value)| {
                let target = this.unit(unit)?;
                let def = this.battle().library.keyword(&keyword).ok_or_else(|| {
                    mlua::Error::runtime(format!("unknown keyword \"{keyword}\""))
                })?;
                let param = match (&def.param, &n) {
                    (None, Value::Nil) => None,
                    (Some(_), Value::Integer(_)) => Some(amount(&n, -MAX_AMOUNT, MAX_AMOUNT)?),
                    (Some(_), _) => {
                        return Err(mlua::Error::runtime(format!(
                            "keyword \"{keyword}\" needs an integer parameter"
                        )));
                    }
                    (None, _) => {
                        return Err(mlua::Error::runtime(format!(
                            "keyword \"{keyword}\" takes no parameter"
                        )));
                    }
                };
                let turns = match opts {
                    Value::Nil => None,
                    Value::Table(t) => {
                        let mut turns = None;
                        for pair in t.pairs::<Value, Value>() {
                            let (k, v) = pair?;
                            match k {
                                Value::String(s) if s.to_string_lossy() == "turns" => {
                                    turns = Some(amount(&v, 1, MAX_AMOUNT)? as u32);
                                }
                                other => {
                                    return Err(mlua::Error::runtime(format!(
                                        "add_status options allow only turns, not {}",
                                        other.to_string().unwrap_or_default()
                                    )));
                                }
                            }
                        }
                        turns
                    }
                    other => {
                        return Err(mlua::Error::runtime(format!(
                            "add_status options must be a table, not a {}",
                            other.type_name()
                        )));
                    }
                };
                let (b, out) = this.act("add_status")?;
                let u = b.unit_mut(target).expect("checked");
                u.temporaries
                    .retain(|t| !matches!(t, Temporary::Status(s) if s.keyword == keyword));
                u.temporaries.push(Temporary::Status(Status {
                    keyword: keyword.clone(),
                    param,
                    turns,
                }));
                out.events.push(Event::StatusAdded {
                    unit: target,
                    keyword,
                });
                Ok(())
            },
        );
        m.add_method_mut(
            "remove_status",
            |_, this, (unit, keyword): (i64, String)| {
                let target = this.unit(unit)?;
                let (b, out) = this.act("remove_status")?;
                let u = b.unit_mut(target).expect("checked");
                let before = u.temporaries.len();
                u.temporaries
                    .retain(|t| !matches!(t, Temporary::Status(s) if s.keyword == keyword));
                if u.temporaries.len() != before {
                    out.events.push(Event::StatusRemoved {
                        unit: target,
                        keyword,
                    });
                }
                Ok(())
            },
        );
        m.add_method_mut("draw", |_, this, n: Value| {
            let n = amount(&n, 0, MAX_AMOUNT)?;
            let (b, out) = this.act("draw")?;
            out.events.extend(b.draw(n as usize));
            Ok(())
        });
        m.add_method_mut("gain_energy", |_, this, n: Value| {
            let n = amount(&n, 0, MAX_AMOUNT)? as u32;
            let (b, out) = this.act("gain_energy")?;
            b.energy = b.energy.saturating_add(n);
            out.events.push(Event::EnergyGained(n));
            Ok(())
        });
    }
}
