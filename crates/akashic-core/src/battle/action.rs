use crate::{CardInstanceId, Row, UnitId};

/// What a controller can do on the player's turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Play a card from hand. `row` is used by creatures, `target` by cards that target a unit.
    PlayCard {
        card: CardInstanceId,
        row: Option<Row>,
        target: Option<UnitId>,
    },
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
}

impl super::Battle {
    /// Every action `apply` would accept right now, except custom attack declarations:
    /// for attacks it offers the auto plan and "no attacks". Build other declarations from
    /// `attack_options()`. Empty when the battle is over.
    pub fn legal_actions(&self) -> Vec<Action> {
        if matches!(self.phase, super::Phase::Finished(_)) {
            return Vec::new();
        }
        let targets: Vec<Option<UnitId>> = std::iter::once(None)
            .chain(self.units().map(|u| Some(u.id)))
            .collect();
        let mut actions = Vec::new();
        for &card in &self.hand {
            let rows: &[Option<Row>] =
                if matches!(self.card_def(card).kind, crate::CardKind::Creature { .. }) {
                    &[Some(Row::Front), Some(Row::Back)]
                } else {
                    &[None]
                };
            let needs_target = self.card_needs_target(card);
            for &row in rows {
                for &target in &targets {
                    if needs_target != target.is_some() {
                        continue;
                    }
                    if self.validate_play(card, row, target).is_ok() {
                        actions.push(Action::PlayCard { card, row, target });
                    }
                }
            }
        }
        for (slot, &card) in self.stock.iter().enumerate() {
            let (kind, _) = self.card_def(card).kind.effects().expect("consumable");
            let needs_target = self.card_needs_target(card);
            for &target in &targets {
                if needs_target == target.is_some() && self.validate_target(kind, target).is_ok() {
                    actions.push(Action::UseStocked { slot, target });
                }
            }
        }
        let plan = self.auto_attack_plan();
        if !plan.is_empty() {
            actions.push(Action::DeclareAttacks(plan));
        }
        actions.push(Action::DeclareAttacks(Vec::new()));
        actions
    }

    /// Whether playing this card takes a unit target.
    fn card_needs_target(&self, card: CardInstanceId) -> bool {
        use crate::{CardKind, TargetKind};
        match &self.card_def(card).kind {
            CardKind::Creature { .. } => false,
            CardKind::Equipment { .. } => true,
            kind => matches!(
                kind.effects().map(|(t, _)| t),
                Some(TargetKind::AllyUnit | TargetKind::EnemyUnit | TargetKind::AnyUnit)
            ),
        }
    }
}
