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
    let b = common::battle(&["spark"; 3], &["goblin"]);
    assert_eq!(b.hand().len(), 3);
    assert_eq!(b.deck_len(), 0);
}

#[test]
fn unknown_ids_and_overfull_rows_fail_setup() {
    let err = Battle::new(common::library(), common::setup(&["nope"], &["goblin"])).unwrap_err();
    assert_eq!(err, SetupError::UnknownCard("nope".into()));
    let err = Battle::new(common::library(), common::setup(&["spark"], &["nope"])).unwrap_err();
    assert_eq!(err, SetupError::UnknownMonster("nope".into()));
    let err =
        Battle::new(common::library(), common::setup(&["spark"], &["goblin"; 4])).unwrap_err();
    assert_eq!(err, SetupError::RowFull(Row::Front));
}

#[test]
fn deck_list_is_counts_sorted() {
    let b = common::battle(&["spark", "golem", "spark"], &["goblin"]);
    assert_eq!(
        b.deck_list(),
        vec![("golem".to_string(), 1), ("spark".to_string(), 2)]
    );
}

#[test]
fn player_unit_reflects_setup() {
    let b = common::battle(&["spark"], &["goblin"]);
    let p = b.unit(b.player_id()).unwrap();
    assert_eq!(
        (p.hp, p.max_hp(), b.attack(p.id), p.row),
        (30, 30, 2, Row::Back)
    );
}
