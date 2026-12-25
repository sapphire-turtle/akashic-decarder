use crate::{CardInstanceId, KeywordRef, Row, SideId, Token, UnitId};

/// Where a unit came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnitSource {
    Player,
    Creature(CardInstanceId),
    Monster(String),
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
    pub tokens: Vec<Token>,
    pub equipment: Vec<CardInstanceId>,
    pub(crate) base_max_hp: u32,
    pub(crate) base_attack: u32,
    pub(crate) keywords: Vec<KeywordRef>,
    pub(crate) bonus_attack: i32,
    pub(crate) bonus_hp: i32,
    pub(crate) bonus_defense: u32,
    /// Index into the monster's intent list; `None` for non-monsters.
    pub(crate) intent_index: Option<usize>,
}

impl Unit {
    pub(crate) fn new(id: UnitId, side: SideId, row: Row, name: String, hp: u32, attack: u32, source: UnitSource) -> Self {
        Unit {
            id,
            side,
            row,
            name,
            hp,
            source,
            summoning_sick: false,
            tokens: Vec::new(),
            equipment: Vec::new(),
            base_max_hp: hp,
            base_attack: attack,
            keywords: Vec::new(),
            bonus_attack: 0,
            bonus_hp: 0,
            bonus_defense: 0,
            intent_index: None,
        }
    }

    /// Base attack plus equipment and Attack tokens, never below 0.
    pub fn attack(&self) -> u32 {
        let tokens: i32 = self.tokens.iter().map(|t| if let Token::Attack(n) = t { *n } else { 0 }).sum();
        (self.base_attack as i64 + self.bonus_attack as i64 + tokens as i64).max(0) as u32
    }

    /// Damage reduction per damage instance, from equipment and Defense tokens.
    pub fn defense(&self) -> u32 {
        let tokens: u32 = self.tokens.iter().map(|t| if let Token::Defense(n) = t { *n } else { 0 }).sum();
        self.bonus_defense + tokens
    }

    /// Maximum HP including equipment, never below 1.
    pub fn max_hp(&self) -> u32 {
        (self.base_max_hp as i64 + self.bonus_hp as i64).max(1) as u32
    }

    pub fn has_keyword(&self, keyword: &str) -> bool {
        self.keywords.iter().any(|k| k.0 == keyword)
    }

    /// The parameter of a keyword this unit has, if any.
    pub fn keyword_param(&self, keyword: &str) -> Option<i64> {
        self.keywords.iter().find(|k| k.0 == keyword).and_then(|k| k.1)
    }

    /// The unit's keywords, as their sources gave them.
    pub fn keywords(&self) -> &[KeywordRef] {
        &self.keywords
    }

    pub fn is_player(&self) -> bool {
        self.source == UnitSource::Player
    }
}
