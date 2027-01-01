mod common;

use akashic_core::{Battle, CardInstanceId, Intent, Row, SetupError, UnitId};

#[test]
fn opening_hand_is_first_five_in_order() {
    let b = common::battle(&["spark"; 7], &["goblin"]);
    assert_eq!(
        b.hand(),
        &(0..5).map(CardInstanceId).collect::<Vec<_>>()[..]
    );
    assert_eq!((b.deck_len(), b.energy(), b.turn()), (2, 3, 1));
    assert_eq!(b.unit(UnitId(1)).unwrap().name, "goblin");
    assert!(matches!(
        b.intent(UnitId(1)),
        Some(Intent::Attack { damage: 3 })
    ));
}

#[test]
fn same_seed_same_shuffle() {
    let deck = [
        "spark", "blizzard", "squire", "golem", "thorn", "lord", "bow", "shield", "potion", "drain",
    ];
    let make = |seed| {
        let mut s = common::setup(&deck, &["goblin"]);
        s.shuffle_deck = true;
        s.seed = seed;
        Battle::new(common::library(), s).unwrap()
    };
    assert_eq!(make(7).hand(), make(7).hand());
    assert_ne!(make(7).hand(), make(8).hand());
}

#[test]
fn draw_stops_when_deck_and_discard_empty() {
    // A 3-card deck with a 3-card hand: the opening draw takes all three, so the deck and the
    // discard are both empty and any further draw is a no-op.
    let mut setup = common::setup(&["spark"; 3], &["goblin"]);
    setup.config.hand_size = 3;
    let b = Battle::new(common::library(), setup).unwrap();
    assert_eq!(b.hand().len(), 3);
    assert_eq!(b.deck_len(), 0);
}

#[test]
fn unknown_ids_and_overfull_rows_fail_setup() {
    let err = Battle::new(
        common::library(),
        common::setup(&common::pad(&["nope"]), &["goblin"]),
    )
    .unwrap_err();
    assert_eq!(err, SetupError::UnknownCard("nope".into()));
    let err = Battle::new(
        common::library(),
        common::setup(&common::pad(&["spark"]), &["nope"]),
    )
    .unwrap_err();
    assert_eq!(err, SetupError::UnknownMonster("nope".into()));
    let err = Battle::new(
        common::library(),
        common::setup(&common::pad(&["spark"]), &["goblin"; 4]),
    )
    .unwrap_err();
    assert_eq!(err, SetupError::RowFull(Row::Front));
}

#[test]
fn deck_list_is_counts_sorted() {
    let b = common::battle(&["spark", "golem", "spark", "spark", "spark"], &["goblin"]);
    assert_eq!(
        b.deck_list(),
        vec![("golem".to_string(), 1), ("spark".to_string(), 4)]
    );
}

#[test]
fn player_unit_reflects_setup() {
    let b = common::battle(&["spark", "spark", "spark", "spark", "spark"], &["goblin"]);
    let p = b.unit(b.player_id()).unwrap();
    assert_eq!(
        (p.hp, p.max_hp(), b.attack(p.id), p.row),
        (30, 30, 2, Row::Back)
    );
}

/// The opening hand is `hand_size` cards, so a deck shorter than that cannot open one: the
/// setup must say so rather than hand out a short hand and let the battle run on it.
#[test]
fn a_deck_shorter_than_the_hand_size_is_refused() {
    let cfg = akashic_core::RulesConfig {
        hand_size: 7,
        ..Default::default()
    };
    let err = Battle::new(
        common::library(),
        common::setup_with(&["spark"; 5], &["goblin"], cfg),
    )
    .unwrap_err();
    assert_eq!(
        err,
        SetupError::HandTooSmall {
            hand_size: 7,
            cards: 5
        }
    );
    // A deck longer than the hand is fine: the draw stops when the deck and discard run out.
    let cfg = akashic_core::RulesConfig {
        hand_size: 1,
        ..Default::default()
    };
    assert!(
        Battle::new(
            common::library(),
            common::setup_with(&["spark"; 4], &["goblin"], cfg)
        )
        .is_ok()
    );
}

/// The same bound on the other side: a monster row that starts fuller than its cap.
#[test]
fn a_setup_row_fuller_than_its_cap_is_refused() {
    let cfg = akashic_core::RulesConfig {
        back_cap: 3,
        ..Default::default()
    };
    let mut setup = common::setup_with(&["spark"], &["goblin"; 4], cfg);
    setup.config.hand_size = setup.deck.len();
    let err = Battle::new(common::library(), setup).unwrap_err();
    assert_eq!(err, SetupError::RowFull(Row::Front));
}

/// The player unit occupies a row too, so a zero cap on the player's own row is a full row.
#[test]
fn a_player_row_with_no_room_is_refused() {
    let cfg = akashic_core::RulesConfig {
        front_cap: 0,
        ..Default::default()
    };
    let mut setup = common::setup_with(&["spark"; 6], &["goblin"], cfg);
    setup.player.row = Row::Front;
    setup.config.hand_size = 1;
    let err = Battle::new(common::library(), setup).unwrap_err();
    assert_eq!(err, SetupError::RowFull(Row::Front));
}

/// A cap that leaves room for the player is not a reason to refuse the battle.
#[test]
fn a_player_row_with_room_is_accepted() {
    let cfg = akashic_core::RulesConfig {
        front_cap: 1,
        ..Default::default()
    };
    let mut setup = common::setup_with(&["spark"; 6], &["goblin"], cfg);
    setup.player.row = Row::Front;
    setup.config.hand_size = 1;
    assert!(Battle::new(common::library(), setup).is_ok());
}
