use crate::{CardInstanceId, Intent, Outcome, Row, SideId, Token, UnitId};

/// Something that happened, in order. Used for animation and for AI logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    TurnStarted {
        turn: u32,
    },
    EnergySet(u32),
    Drew(CardInstanceId),
    Reshuffled,
    IntentTelegraphed {
        unit: UnitId,
        intent: Intent,
    },
    CardPlayed {
        card: CardInstanceId,
        by: SideId,
    },
    Summoned {
        unit: UnitId,
        row: Row,
    },
    Equipped {
        card: CardInstanceId,
        unit: UnitId,
    },
    Stocked {
        card: CardInstanceId,
        slot: usize,
    },
    Attacked {
        attacker: UnitId,
        target: UnitId,
        damage: u32,
    },
    Damaged {
        unit: UnitId,
        amount: u32,
    },
    Healed {
        unit: UnitId,
        amount: u32,
    },
    TokenAdded {
        unit: UnitId,
        token: Token,
    },
    EnergyGained(u32),
    Died {
        unit: UnitId,
    },
    HandDiscarded(Vec<CardInstanceId>),
    UpkeepPaid(u32),
    BattleEnded(Outcome),
    Activated {
        unit: UnitId,
        ability: String,
    },
    StatusAdded {
        unit: UnitId,
        keyword: String,
    },
    StatusRemoved {
        unit: UnitId,
        keyword: String,
    },
    /// A script failed; what it did was rolled back. `hook` is `"<script>.<hook>"`.
    ScriptError {
        hook: String,
        message: String,
    },
    /// A hook was not run because triggers nested too deep.
    TriggerSkipped {
        hook: String,
    },
}
