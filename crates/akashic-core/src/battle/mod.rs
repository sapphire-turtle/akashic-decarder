//! The battle state machine.

mod ability;
mod action;
mod combat;
mod ctx;
mod enemy;
mod hooks;
mod play;
mod unit;
mod zones;

use std::collections::BTreeMap;
use std::sync::Arc;

use rand::SeedableRng;
use rand::seq::SliceRandom;
use rand_chacha::ChaCha8Rng;

pub use ability::AbilityInfo;
pub use action::{Action, ActionError, AttackDecl};
pub use unit::{Status, Temporary, Unit, UnitSource};

use crate::{
    CardDef, CardInstanceId, CardLibrary, ENEMY_SIDE, Event, Intent, PLAYER_SIDE, Row, RulesConfig,
    UnitId,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSetup {
    pub hp: u32,
    pub max_hp: u32,
    pub attack: u32,
    pub row: Row,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleSetup {
    pub player: PlayerSetup,
    /// Card ids; `CardInstanceId(i)` is the i-th entry.
    pub deck: Vec<String>,
    /// Monster ids, placed in their rows in this order.
    pub enemies: Vec<String>,
    pub config: RulesConfig,
    pub seed: u64,
    /// When false, the deck is drawn in list order (first entry first). For tests.
    pub shuffle_deck: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SetupError {
    #[error("unknown card: {0}")]
    UnknownCard(String),
    #[error("unknown monster: {0}")]
    UnknownMonster(String),
    #[error("too many units in the {0:?} row")]
    RowFull(Row),
    /// The setup dealt more cards than the rules allow to be held at once.
    /// The deck is shorter than the opening hand, so the battle would open with fewer cards
    /// than the rules say a hand holds.
    #[error("the deck holds {cards} cards, fewer than hand_size {hand_size}")]
    HandTooSmall { hand_size: usize, cards: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Victory {
        player_hp: u32,
    },
    Defeat,
    /// A script exhausted the engine (memory); `Battle::fault` has the message.
    Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    PlayerTurn,
    Finished(Outcome),
}

/// One battle: the player's side against monsters.
#[derive(Clone, Debug)]
pub struct Battle {
    pub(crate) library: Arc<CardLibrary>,
    pub(crate) config: RulesConfig,
    pub(crate) rng: ChaCha8Rng,
    pub(crate) shuffle_deck: bool,
    /// Card id of each card instance, indexed by `CardInstanceId`.
    pub(crate) cards: Vec<String>,
    /// Top of the deck is the last element.
    pub(crate) deck: Vec<CardInstanceId>,
    pub(crate) hand: Vec<CardInstanceId>,
    pub(crate) discard: Vec<CardInstanceId>,
    pub(crate) stock: Vec<CardInstanceId>,
    /// Living units, ordered by id.
    pub(crate) units: Vec<Unit>,
    pub(crate) next_unit_id: u32,
    pub(crate) energy: u32,
    pub(crate) turn: u32,
    pub(crate) phase: Phase,
    /// How many hook calls are running inside each other.
    pub(crate) hook_depth: u32,
    /// Integers scripts keep with `ctx:set`, by (unit, script key, key).
    pub(crate) memory: BTreeMap<(UnitId, String, String), i64>,
    /// The first engine fault. Set from read-only queries too, so it lives in a cell.
    pub(crate) fault: std::sync::OnceLock<String>,
}

impl Battle {
    pub fn new(library: Arc<CardLibrary>, setup: BattleSetup) -> Result<Battle, SetupError> {
        for id in &setup.deck {
            if library.card(id).is_none() {
                return Err(SetupError::UnknownCard(id.clone()));
            }
        }
        // The player unit itself occupies a row, so a row with no cap leaves it nowhere to stand.
        if setup.config.row_cap(setup.player.row) == 0 {
            return Err(SetupError::RowFull(setup.player.row));
        }
        let mut player = Unit::new(
            UnitId(0),
            PLAYER_SIDE,
            setup.player.row,
            "player".to_string(),
            setup.player.hp.min(setup.player.max_hp),
            setup.player.attack,
            UnitSource::Player,
        );
        player.base_max_hp = setup.player.max_hp;

        // The opening hand is `hand_size` cards, so a deck of that many or fewer always opens
        // full. A longer deck is fine: the draw stops when the deck and the discard run out.
        if setup.deck.len() < setup.config.hand_size {
            return Err(SetupError::HandTooSmall {
                hand_size: setup.config.hand_size,
                cards: setup.deck.len(),
            });
        }
        let mut battle = Battle {
            config: setup.config,
            rng: ChaCha8Rng::seed_from_u64(setup.seed),
            shuffle_deck: setup.shuffle_deck,
            cards: setup.deck.clone(),
            deck: (0..setup.deck.len() as u32)
                .rev()
                .map(CardInstanceId)
                .collect(),
            hand: Vec::new(),
            discard: Vec::new(),
            stock: Vec::new(),
            units: vec![player],
            next_unit_id: 1,
            energy: 0,
            turn: 1,
            phase: Phase::PlayerTurn,
            hook_depth: 0,
            memory: BTreeMap::new(),
            fault: std::sync::OnceLock::new(),
            library,
        };

        for id in &setup.enemies {
            let def = battle
                .library
                .monster(id)
                .ok_or_else(|| SetupError::UnknownMonster(id.clone()))?
                .clone();
            if battle.row_count(ENEMY_SIDE, def.row) >= battle.config.row_cap(def.row) {
                return Err(SetupError::RowFull(def.row));
            }
            let unit = Unit::new(
                battle.alloc_unit_id(),
                ENEMY_SIDE,
                def.row,
                def.name.clone(),
                def.hp,
                def.attack,
                UnitSource::Monster(def.id.clone()),
            );
            battle.units.push(unit);
        }
        if battle.shuffle_deck {
            battle.deck.shuffle(&mut battle.rng);
        }
        let monsters: Vec<UnitId> = battle
            .units
            .iter()
            .filter(|u| u.side == ENEMY_SIDE)
            .map(|u| u.id)
            .collect();
        for m in monsters {
            battle.dispatch(m, "on_enter", &[], ctx::Mode::Act);
        }
        battle.finish_batch();
        for m in battle.monster_ids() {
            battle.choose_intent(m, true);
        }
        battle.start_player_turn();
        battle.settle_fault();
        Ok(battle)
    }

    /// Start of the player's turn: refill energy, pay upkeep, draw up to hand size.
    /// Upkeep that cannot be fully paid takes all remaining energy.
    pub(crate) fn start_player_turn(&mut self) -> Vec<Event> {
        let mut events = vec![Event::TurnStarted { turn: self.turn }];
        self.energy = self.config.max_energy;
        events.push(Event::EnergySet(self.energy));
        let upkeep = self.upkeep().min(self.energy);
        if upkeep > 0 {
            self.energy -= upkeep;
            events.push(Event::UpkeepPaid(upkeep));
        }
        events.extend(self.draw_to_hand_size());
        events.extend(self.dispatch_side(PLAYER_SIDE, "on_turn_start"));
        events
    }

    pub(crate) fn alloc_unit_id(&mut self) -> UnitId {
        let id = UnitId(self.next_unit_id);
        self.next_unit_id += 1;
        id
    }

    pub(crate) fn unit_mut(&mut self, id: UnitId) -> Option<&mut Unit> {
        self.units.iter_mut().find(|u| u.id == id)
    }

    pub(crate) fn row_count(&self, side: crate::SideId, row: Row) -> usize {
        self.units
            .iter()
            .filter(|u| u.side == side && u.row == row)
            .count()
    }

    pub fn phase(&self) -> Phase {
        if self.fault.get().is_some() {
            Phase::Finished(Outcome::Fault)
        } else {
            self.phase
        }
    }

    /// The card library this battle plays with.
    pub fn library(&self) -> &Arc<CardLibrary> {
        &self.library
    }

    /// The message of the engine fault that ended the battle, if one did.
    pub fn fault(&self) -> Option<&str> {
        self.fault.get().map(String::as_str)
    }

    /// Records an engine fault and ends the battle with it, unless it is already over.
    pub(crate) fn record_fault(&mut self, message: String) -> Option<Event> {
        let _ = self.fault.set(message);
        self.settle_fault()
    }

    /// Ends the battle if a fault was recorded (a read-only query can record one).
    pub(crate) fn settle_fault(&mut self) -> Option<Event> {
        if self.fault.get().is_some() && self.phase != Phase::Finished(Outcome::Fault) {
            self.phase = Phase::Finished(Outcome::Fault);
            return Some(Event::BattleEnded(Outcome::Fault));
        }
        None
    }

    pub fn energy(&self) -> u32 {
        self.energy
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }

    pub fn config(&self) -> &RulesConfig {
        &self.config
    }

    pub fn hand(&self) -> &[CardInstanceId] {
        &self.hand
    }

    pub fn deck_len(&self) -> usize {
        self.deck.len()
    }

    pub fn discard(&self) -> &[CardInstanceId] {
        &self.discard
    }

    pub fn stock(&self) -> &[CardInstanceId] {
        &self.stock
    }

    /// Definition of a card instance. Panics on an id that does not belong to this battle.
    pub fn card_def(&self, card: CardInstanceId) -> &CardDef {
        self.library
            .card(&self.cards[card.0 as usize])
            .expect("validated at setup")
    }

    /// Living units, ordered by id.
    pub fn units(&self) -> impl Iterator<Item = &Unit> {
        self.units.iter()
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    pub fn player_id(&self) -> UnitId {
        UnitId(0)
    }

    /// The telegraphed next action of a monster.
    pub fn intent(&self, unit: UnitId) -> Option<&Intent> {
        self.unit(unit)?.intent.as_ref()
    }

    /// The player's deck list (public information): card id and count, sorted by id.
    pub fn deck_list(&self) -> Vec<(String, usize)> {
        let mut counts = BTreeMap::new();
        for id in &self.cards {
            *counts.entry(id.clone()).or_insert(0) += 1;
        }
        counts.into_iter().collect()
    }
}
