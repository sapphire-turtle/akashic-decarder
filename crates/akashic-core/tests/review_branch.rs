mod common;

use std::sync::Arc;

use akashic_core::{
    Action, Battle, BattleSetup, CardInstanceId, CardLibrary, Event, Outcome, Phase, PlayerSetup,
    Row, RulesConfig, Token, UnitId,
};

/// The player's HP pool. Not public — the engine tracks it as a unit, so a
/// test reads it the same way.
fn player_hp(b: &Battle) -> u32 {
    b.unit(b.player_id()).map(|u| u.hp).unwrap_or(0)
}

fn play(b: &mut Battle, card: u32, target: Option<u32>) -> Vec<Event> {
    b.apply(Action::PlayCard {
        card: CardInstanceId(card),
        row: None,
        target: target.map(UnitId),
    })
    .expect("play")
}

/// A battle whose monster telegraphs `AddToken { to: AllAllies }` and is
/// placed on `row`. `brute` is the engine's own front-row monster and stays
/// alive, so a token batch that only reached the warlord's row is visible.
fn rally_battle(row: Row) -> Battle {
    // MONSTERS already ends with `]`; the new monster goes in before it.
    let base = common::MONSTERS.trim_end();
    let at = base.rfind(']').expect("MONSTERS is a list");
    let monsters = format!(
        r#"{}
    (id: "warlord", name: "warlord", hp: 10, row: {row:?}, target_rule: First,
        intents: [AddToken(token: Attack(2), to: AllAllies), Attack(damage: 3)]),
]"#,
        &base[..at]
    );
    let library = Arc::new(
        CardLibrary::load(&common::sources(common::CARDS, &monsters, "", &[]))
            .expect("test library parses"),
    );
    let setup = BattleSetup {
        player: PlayerSetup {
            hp: 30,
            max_hp: 30,
            attack: 2,
            row: Row::Front,
        },
        deck: vec![
            "potion".to_string(),
            "meditate".to_string(),
            "spark".to_string(),
            "spark".to_string(),
            "spark".to_string(),
        ],
        enemies: vec![
            "goblin".to_string(),
            "archer".to_string(),
            "brute".to_string(),
        ],
        config: RulesConfig::default(),
        seed: 7,
        shuffle_deck: false,
    };
    let mut b = Battle::new(library, setup).expect("valid setup");
    let brute = b.units().find(|u| u.name == "brute").expect("brute").id;
    assert_eq!(
        b.unit(brute).unwrap().row,
        row,
        "the fixture's monster is the one whose row the test asks about"
    );

    b.apply(Action::DeclareAttacks(vec![])).unwrap();

    let u = b.unit(brute).expect("alive");
    assert!(
        u.tokens().any(|t| *t == Token::Attack(2)),
        "{row:?}-row monster got no token: {u:?}"
    );
    b
}

/// `HealPlayer` restores the player's HP pool, not a unit's. The player is
/// damaged first so the two are distinguishable.
#[test]
fn heal_player_heals_the_player_and_not_a_unit() {
    let mut b = rally_battle(Row::Front);
    let brute = b.units().find(|u| u.name == "brute").expect("brute").id;
    // Damage the player, then heal it.
    b.apply(Action::DeclareAttacks(vec![])).unwrap();
    let hurt = player_hp(&b);
    assert!(hurt < 30, "the monster's attack should have landed");

    // A consumable is stocked, not played: the heal fires on use.
    let played = play(&mut b, 0, None);
    assert!(
        played.iter().any(|e| matches!(e, Event::Stocked { .. })),
        "the consumable should be stocked: {played:?}"
    );
    let ev = b
        .apply(Action::UseStocked {
            slot: 0,
            target: None,
        })
        .unwrap();
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::Healed { amount: 5, .. })),
        "Potion should heal 5: {ev:?}"
    );
    assert_eq!(
        player_hp(&b),
        hurt + 5,
        "the player's pool is what HealPlayer restores"
    );
    assert_eq!(
        b.unit(brute).expect("brute").hp,
        20,
        "a monster's HP is untouched by HealPlayer"
    );
}

/// The battle ends when the player's pool reaches zero — the same pool
/// `HealPlayer` restores.
#[test]
fn the_battle_ends_on_the_players_pool() {
    let mut b = rally_battle(Row::Front);
    for _ in 0..12 {
        if matches!(b.phase(), Phase::Finished(_)) {
            break;
        }
        b.apply(Action::DeclareAttacks(vec![])).unwrap();
    }
    assert!(
        matches!(b.phase(), Phase::Finished(Outcome::Defeat)),
        "12 turns of monster attacks should end the battle: {:?}",
        b.phase()
    );
    assert_eq!(player_hp(&b), 0, "the player's pool is what runs out");
}
