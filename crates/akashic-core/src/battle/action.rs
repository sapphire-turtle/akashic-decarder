use crate::{CardInstanceId, Row, UnitId};

/// What a controller can do on the player's turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Play a card from hand. `row` is used by creatures, `target` by cards that target a unit.
    PlayCard { card: CardInstanceId, row: Option<Row>, target: Option<UnitId> },
    /// Use a stocked consumable; costs no energy.
    UseStocked { slot: usize, target: Option<UnitId> },
    /// Declare all attacks at once. Resolves them and ends the turn.
    DeclareAttacks(Vec<AttackDecl>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackDecl {
    pub attacker: UnitId,
    pub target: UnitId,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum ActionError {
    #[error("the battle is over")]
    BattleOver,
    #[error("that card is not in hand")]
    NotInHand,
    #[error("not enough energy")]
    NotEnoughEnergy,
    #[error("a creature needs a row")]
    RowRequired,
    #[error("that row is full")]
    RowFull,
    #[error("this card needs a target")]
    TargetRequired,
    #[error("invalid target")]
    InvalidTarget,
    #[error("the stock is full")]
    StockFull,
    #[error("that stock slot is empty")]
    EmptyStockSlot,
    #[error("unit {0:?} cannot attack")]
    InvalidAttacker(UnitId),
    #[error("unit {0:?} declared more than once")]
    DuplicateAttacker(UnitId),
    #[error("unit {attacker:?} cannot reach {target:?}")]
    UnreachableTarget { attacker: UnitId, target: UnitId },
    #[error("not implemented yet")]
    NotImplemented,
}
