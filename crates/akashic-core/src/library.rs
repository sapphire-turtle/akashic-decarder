use std::collections::HashMap;

use crate::{CardDef, MonsterDef};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LoadError {
    #[error("failed to parse data: {0}")]
    Parse(String),
    #[error("duplicate id: {0}")]
    DuplicateId(String),
    #[error("monster has no intents: {0}")]
    EmptyIntents(String),
}

/// All card and monster definitions available to battles.
#[derive(Clone, Debug, Default)]
pub struct CardLibrary {
    cards: HashMap<String, CardDef>,
    monsters: HashMap<String, MonsterDef>,
}

impl CardLibrary {
    /// Parses RON lists of `CardDef` and `MonsterDef`.
    pub fn from_ron(cards: &str, monsters: &str) -> Result<Self, LoadError> {
        let cards: Vec<CardDef> =
            ron::from_str(cards).map_err(|e| LoadError::Parse(e.to_string()))?;
        let monsters: Vec<MonsterDef> =
            ron::from_str(monsters).map_err(|e| LoadError::Parse(e.to_string()))?;
        let mut lib = CardLibrary::default();
        for card in cards {
            if lib.cards.contains_key(&card.id) {
                return Err(LoadError::DuplicateId(card.id));
            }
            lib.cards.insert(card.id.clone(), card);
        }
        for monster in monsters {
            if lib.monsters.contains_key(&monster.id) {
                return Err(LoadError::DuplicateId(monster.id));
            }
            if monster.intents.is_empty() {
                return Err(LoadError::EmptyIntents(monster.id));
            }
            lib.monsters.insert(monster.id.clone(), monster);
        }
        Ok(lib)
    }

    pub fn card(&self, id: &str) -> Option<&CardDef> {
        self.cards.get(id)
    }

    pub fn monster(&self, id: &str) -> Option<&MonsterDef> {
        self.monsters.get(id)
    }
}
