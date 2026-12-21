//! Card and monster definitions, as loaded from data files.

use serde::{Deserialize, Serialize};

use crate::Row;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardDef {
    pub id: String,
    pub name: String,
    pub cost: u32,
    pub kind: CardKind,
    /// Presentation only; never needed to play and never shown to AIs.
    #[serde(default)]
    pub flavor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CardKind {
    Creature {
        attack: u32,
        hp: u32,
        #[serde(default)]
        keywords: Vec<Keyword>,
        #[serde(default)]
        upkeep: u32,
    },
    Equipment {
        #[serde(default)]
        attack: i32,
        #[serde(default)]
        hp: i32,
        #[serde(default)]
        defense: u32,
        #[serde(default)]
        keywords: Vec<Keyword>,
    },
    Consumable {
        target: TargetKind,
        effects: Vec<Effect>,
    },
    Alteration {
        target: TargetKind,
        effects: Vec<Effect>,
    },
    Phenomenon {
        target: TargetKind,
        effects: Vec<Effect>,
    },
    Skill {
        target: TargetKind,
        effects: Vec<Effect>,
    },
}

impl CardKind {
    /// Creatures, equipment and consumables stay in play; the rest are one-shots.
    pub fn is_permanent(&self) -> bool {
        matches!(
            self,
            CardKind::Creature { .. } | CardKind::Equipment { .. } | CardKind::Consumable { .. }
        )
    }

    /// Target kind and effects of a card that has effects (not creatures or equipment).
    pub fn effects(&self) -> Option<(TargetKind, &[Effect])> {
        match self {
            CardKind::Consumable { target, effects }
            | CardKind::Alteration { target, effects }
            | CardKind::Phenomenon { target, effects }
            | CardKind::Skill { target, effects } => Some((*target, effects)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Keyword {
    Ranged,
    Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetKind {
    None,
    AllyUnit,
    EnemyUnit,
    AnyUnit,
    AllEnemies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Damage(u32),
    Heal(u32),
    HealPlayer(u32),
    AddToken(Token),
    Draw(u32),
    GainEnergy(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Token {
    Attack(i32),
    Defense(u32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonsterDef {
    pub id: String,
    pub name: String,
    pub hp: u32,
    /// Used only by Counter; attack intents carry their own damage.
    #[serde(default)]
    pub attack: u32,
    pub row: Row,
    #[serde(default)]
    pub keywords: Vec<Keyword>,
    pub target_rule: AttackTargetRule,
    pub intents: Vec<Intent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Intent {
    Attack { damage: u32 },
    AddToken { token: Token, to: IntentTarget },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntentTarget {
    SelfUnit,
    AllAllies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackTargetRule {
    First,
    LowestHp,
    PreferPlayer,
}
