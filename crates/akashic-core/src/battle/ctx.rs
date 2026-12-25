//! `ctx`, the only way scripts reach the battle (spec 5.9). What a call may do depends on its
//! mode: queries and choices only read; attack resolution may add hits; actions may change
//! the battle.

use mlua::{UserData, UserDataMethods};

use super::Battle;
use super::hooks::HookOwner;
use crate::{Row, UnitId};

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
    #[allow(dead_code)] // Effects write from a later commit on.
    Write(&'a mut Battle),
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

    fn battle(&self) -> &Battle {
        match &self.access {
            Access::Read(b) => b,
            Access::Write(b) => b,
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
        m.add_method("get", |_, this, (unit, key): (i64, String)| {
            let id = this.unit(unit)?;
            Ok(this.battle().unit(id).expect("checked").memory.get(&key).copied().unwrap_or(0))
        });
    }
}
