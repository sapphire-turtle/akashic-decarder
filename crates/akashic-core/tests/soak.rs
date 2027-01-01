//! Random agents play many battles with the sample data; rules invariants must always hold.

use std::collections::HashSet;
use std::sync::Arc;

use akashic_core::{
    Battle, BattleSetup, CardLibrary, Outcome, PLAYER_SIDE, Phase, PlayerSetup, Row, RulesConfig,
    UnitSource,
};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;

const CARDS: &str = include_str!("../../../data/cards.ron");
const MONSTERS: &str = include_str!("../../../data/monsters.ron");
const DECK: [&str; 10] = [
    "ember",
    "ember",
    "squire",
    "golem",
    "archer_scout",
    "longbow",
    "potion",
    "harden",
    "frost_wind",
    "focus",
];
const ENCOUNTERS: [&[&str]; 3] = [
    &["slime", "goblin"],
    &["goblin", "bandit_archer"],
    &["shell_beetle", "slime"],
];

fn check_invariants(b: &Battle) {
    let c = b.config();
    for u in b.units() {
        assert!(u.hp <= u.max_hp(), "{u:?}");
    }
    for side in [PLAYER_SIDE, akashic_core::ENEMY_SIDE] {
        for row in [Row::Front, Row::Back] {
            assert!(b.units().filter(|u| u.side == side && u.row == row).count() <= c.row_cap(row));
        }
    }
    assert!(b.hand().len() <= c.hand_size);
    assert!(b.stock().len() <= c.stock_slots);
    let mut all: Vec<u32> = Vec::new();
    all.extend(b.hand().iter().map(|c| c.0));
    all.extend(b.discard().iter().map(|c| c.0));
    all.extend(b.stock().iter().map(|c| c.0));
    for u in b.units() {
        if let UnitSource::Creature(card) = u.source {
            all.push(card.0);
        }
        all.extend(u.equipment.iter().map(|c| c.0));
    }
    let unique: HashSet<u32> = all.iter().copied().collect();
    assert_eq!(unique.len(), all.len(), "a card is in two places: {all:?}");
    assert_eq!(
        all.len() + b.deck_len(),
        DECK.len(),
        "a card was lost or created"
    );
}

#[test]
fn random_agents_never_break_invariants() {
    let lib = Arc::new(CardLibrary::from_ron(CARDS, MONSTERS).expect("sample data parses"));
    let (mut victories, mut defeats) = (0, 0);
    for seed in 0..200u64 {
        let setup = BattleSetup {
            player: PlayerSetup {
                hp: 40,
                max_hp: 40,
                attack: 2,
                row: Row::Back,
            },
            deck: DECK.iter().map(|s| s.to_string()).collect(),
            enemies: ENCOUNTERS[seed as usize % ENCOUNTERS.len()]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            config: RulesConfig::default(),
            seed,
            shuffle_deck: true,
        };
        let mut b = Battle::new(lib.clone(), setup).unwrap();
        let mut rng = ChaCha8Rng::seed_from_u64(seed + 10_000);
        check_invariants(&b);
        for _ in 0..300 {
            let actions = b.legal_actions();
            if actions.is_empty() {
                break;
            }
            let action = actions[rng.random_range(0..actions.len())].clone();
            b.apply(action.clone())
                .unwrap_or_else(|e| panic!("seed {seed}: {action:?} rejected: {e}"));
            check_invariants(&b);
        }
        match b.phase() {
            Phase::Finished(Outcome::Victory { .. }) => victories += 1,
            Phase::Finished(Outcome::Defeat) => defeats += 1,
            Phase::PlayerTurn => {}
        }
    }
    assert!(
        victories > 0 && defeats > 0,
        "victories {victories}, defeats {defeats}"
    );
}
