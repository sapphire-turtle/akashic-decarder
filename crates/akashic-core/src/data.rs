//! Card and monster definitions, as loaded from data files.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Row;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardDef {
    pub id: String,
    pub name: String,
    pub cost: u32,
    pub kind: CardKind,
    #[serde(default)]
    pub keywords: Vec<KeywordRef>,
    /// Human text; never shown to AIs.
    #[serde(default)]
    pub text: CardText,
    /// Presentation only; never needed to play and never shown to AIs.
    #[serde(default)]
    pub flavor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CardKind {
    Creature {
        attack: u32,
        hp: u32,
    },
    Equipment {
        #[serde(default)]
        attack: i32,
        #[serde(default)]
        hp: i32,
        #[serde(default)]
        defense: u32,
    },
    Consumable { target: TargetKind, effects: Vec<Effect> },
    Alteration { target: TargetKind, effects: Vec<Effect> },
    Phenomenon { target: TargetKind, effects: Vec<Effect> },
    Skill { target: TargetKind, effects: Vec<Effect> },
}

impl CardKind {
    /// Creatures, equipment and consumables stay in play; the rest are one-shots.
    pub fn is_permanent(&self) -> bool {
        matches!(self, CardKind::Creature { .. } | CardKind::Equipment { .. } | CardKind::Consumable { .. })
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

/// A keyword on a card or monster: its id, and its parameter if the keyword takes one.
/// RON: `("upkeep", Some(1))`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeywordRef(pub String, pub Option<i64>);

/// Text for humans. AIs read scripts instead and never see this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardText {
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub abilities: BTreeMap<String, AbilityText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AbilityText {
    pub name: String,
    pub text: String,
}

/// A keyword definition. Its behavior is the script `keywords/<id>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeywordDef {
    pub id: String,
    pub name: String,
    /// The parameter's name in `text`, as in `{n}`, if the keyword takes one.
    #[serde(default)]
    pub param: Option<String>,
    /// Human text; never shown to AIs.
    pub text: String,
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
    pub keywords: Vec<KeywordRef>,
    #[serde(default)]
    pub text: CardText,
    pub target_rule: AttackTargetRule,
    #[serde(default)]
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
