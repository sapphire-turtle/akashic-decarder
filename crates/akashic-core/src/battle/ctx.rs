//! `ctx`, the only way scripts reach the battle (spec 5.9). What a call may do depends on its
//! mode: queries and choices only read; attack resolution may add hits; actions may change
//! the battle.

use mlua::{UserData, UserDataMethods};

use mlua::Value;

use super::Battle;
use super::hooks::{Hit, HookOwner};
use crate::{Event, Row, UnitId};

/// Largest amount a script may pass to the engine.
pub(crate) const MAX_AMOUNT: i64 = 1_000_000;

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
        Value::Integer(n) => Err(mlua::Error::runtime(format!("amount {n} is outside {lo}..={hi}"))),
        Value::Number(_) => Err(mlua::Error::runtime("amounts must be integers, not floats")),
        other => Err(mlua::Error::runtime(format!("amounts must be integers, not a {}", other.type_name()))),
    }
}

/// What a script call is allowed to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Choose, Attack and Act are used from later commits on.
pub(crate) enum Mode {
    /// A rule query: reads only.
    Query,
    /// Choosing targets or intents: reads and randomness.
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
    #[allow(dead_code)] // Read by acting methods from a later commit on.
    pub(crate) owner: HookOwner,
    #[allow(dead_code)] // Read by acting methods from a later commit on.
    pub(crate) self_unit: UnitId,
    #[allow(dead_code)] // Read by acting methods from a later commit on.
    pub(crate) mode: Mode,
}

impl<'a> Ctx<'a> {
    pub(crate) fn read(battle: &'a Battle, owner: HookOwner, self_unit: UnitId, mode: Mode) -> Ctx<'a> {
        Ctx { access: Access::Read(battle), owner, self_unit, mode }
    }

    pub(crate) fn write(
        battle: &'a mut Battle,
        out: &'a mut Output,
        owner: HookOwner,
        self_unit: UnitId,
        mode: Mode,
    ) -> Ctx<'a> {
        Ctx { access: Access::Write(battle, out), owner, self_unit, mode }
    }

    fn battle(&self) -> &Battle {
        match &self.access {
            Access::Read(b) => b,
            Access::Write(b, _) => b,
        }
    }

    /// The battle and the output, for a method that changes them.
    #[allow(dead_code)] // Acting methods use it from the next commit on.
    fn write_access(&mut self) -> mlua::Result<(&mut Battle, &mut Output)> {
        match &mut self.access {
            Access::Write(b, out) => Ok((b, out)),
            Access::Read(_) => Err(mlua::Error::runtime("this call may not change the battle")),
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
        Ok(b.units.iter().filter(|u| u.hp > 0 && (u.side == side) == same).map(|u| u.id.0 as i64).collect())
    }
}

impl UserData for Ctx<'_> {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("player", |_, this, ()| Ok(this.battle().player_id().0 as i64));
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
        m.add_method("hand_size", |_, this, ()| Ok(this.battle().hand.len() as i64));
        m.add_method("turn", |_, this, ()| Ok(this.battle().turn as i64));
        m.add_method_mut("add_hit", |_, this, (from, to, n): (i64, i64, Value)| {
            if this.mode != Mode::Attack {
                return Err(mlua::Error::runtime("add_hit is only allowed during attack resolution"));
            }
            let (from, to) = (this.unit(from)?, this.unit(to)?);
            let amount = amount(&n, 0, MAX_AMOUNT)?;
            let Access::Write(_, out) = &mut this.access else {
                return Err(mlua::Error::runtime("add_hit needs attack resolution"));
            };
            out.hits.push(Hit { from, to, amount });
            Ok(())
        });
        m.add_method("get", |_, this, (unit, key): (i64, String)| {
            let id = this.unit(unit)?;
            Ok(this.battle().unit(id).expect("checked").memory.get(&key).copied().unwrap_or(0))
        });
    }
}
