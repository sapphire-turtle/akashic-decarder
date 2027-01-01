use crate::{CardInstanceId, Row, SideId, Token, UnitId};

/// Where a unit came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnitSource {
    Player,
    Creature(CardInstanceId),
    Monster(String),
}

/// A keyword put on a unit by an effect, for `turns` of its side's turns or for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub keyword: String,
    pub param: Option<i64>,
    pub turns: Option<u32>,
}

/// Something applied to a unit for a while: layer 4 of its hooks, in the order applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Temporary {
    Token(Token),
    Status(Status),
}

/// A participant on the field.
#[derive(Clone, Debug)]
pub struct Unit {
    pub id: UnitId,
    pub side: SideId,
    pub row: Row,
    pub name: String,
    pub hp: u32,
    pub source: UnitSource,
    pub summoning_sick: bool,
    /// Used an ability this turn; cannot attack or activate until it untaps.
    pub tapped: bool,
    pub temporaries: Vec<Temporary>,
    pub equipment: Vec<CardInstanceId>,
    pub(crate) base_max_hp: u32,
    /// The printed attack: the player's setup attack, a creature's or a monster's.
    pub(crate) base_attack: u32,
    pub(crate) bonus_hp: i32,
    /// A monster's telegraphed next action; `None` when it idles (and for non-monsters).
    pub(crate) intent: Option<crate::Intent>,
    /// Position in the monster's intent list, for monsters without `next_intent`.
    pub(crate) intent_cycle: usize,
}

impl Unit {
    pub(crate) fn new(
        id: UnitId,
        side: SideId,
        row: Row,
        name: String,
        hp: u32,
        attack: u32,
        source: UnitSource,
    ) -> Self {
        Unit {
            id,
            side,
            row,
            name,
            hp,
            source,
            summoning_sick: false,
            tapped: false,
            temporaries: Vec::new(),
            equipment: Vec::new(),
            base_max_hp: hp,
            base_attack: attack,
            bonus_hp: 0,
            intent: None,
            intent_cycle: 0,
        }
    }

    /// Attack and Defense tokens on the unit, in the order they were added.
    pub fn tokens(&self) -> impl Iterator<Item = &Token> {
        self.temporaries.iter().filter_map(|t| match t {
            Temporary::Token(token) => Some(token),
            Temporary::Status(_) => None,
        })
    }

    /// Maximum HP including equipment, never below 1.
    pub fn max_hp(&self) -> u32 {
        (self.base_max_hp as i64 + self.bonus_hp as i64).max(1) as u32
    }

    pub fn is_player(&self) -> bool {
        self.source == UnitSource::Player
    }
}
