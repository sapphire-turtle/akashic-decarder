mod common;

use akashic_core::{
    Action, ActionError, CardInstanceId, Event, Outcome, PLAYER_SIDE, Phase, Row, UnitId,
};
use common::{battle, battle_with, play, unit_named};

#[test]
fn summon_costs_energy_and_is_summoning_sick() {
    let mut b = battle(
        &["golem", "squire", "squire", "squire", "squire"],
        &["slime"],
    );
    let ev = play(&mut b, 0, Some(Row::Front), None).unwrap();
    assert_eq!(b.energy(), 1);
    let g = unit_named(&b, "Golem");
    assert!(g.summoning_sick && g.row == Row::Front && g.side == PLAYER_SIDE);
    assert_eq!((g.hp, b.attack(g.id)), (5, 3));
    assert!(ev.contains(&Event::Summoned {
        unit: g.id,
        row: Row::Front
    }));
    assert!(!b.hand().contains(&CardInstanceId(0)));
}

#[test]
fn creature_requires_row() {
    let mut b = battle(&common::pad(&["golem"]), &["slime"]);
    assert_eq!(play(&mut b, 0, None, None), Err(ActionError::RowRequired));
}

#[test]
fn summon_into_full_row_is_rejected() {
    let mut b = battle_with(&["squire"; 5], &["slime"], |s| {
        s.config.max_energy = 10;
        s.player.row = Row::Front;
    });
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    play(&mut b, 1, Some(Row::Front), None).unwrap();
    let energy = b.energy();
    assert_eq!(
        play(&mut b, 2, Some(Row::Front), None),
        Err(ActionError::RowFull)
    );
    assert_eq!(b.energy(), energy);
    assert!(b.hand().contains(&CardInstanceId(2)));
    assert!(play(&mut b, 2, Some(Row::Back), None).is_ok());
}

#[test]
fn not_enough_energy_is_rejected() {
    let mut b = battle(&common::pad(&["golem", "golem"]), &["slime"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    assert_eq!(
        play(&mut b, 1, Some(Row::Front), None),
        Err(ActionError::NotEnoughEnergy)
    );
    assert!(b.hand().contains(&CardInstanceId(1)));
}

#[test]
fn card_not_in_hand_is_rejected() {
    let mut b = battle(&common::pad(&["spark"; 7]), &["goblin"]);
    assert_eq!(play(&mut b, 6, None, Some(1)), Err(ActionError::NotInHand));
}

#[test]
fn spark_kills_goblin_and_wins() {
    let mut b = battle(&common::pad(&["spark"; 5]), &["goblin"]);
    let ev = play(&mut b, 0, None, Some(1)).unwrap();
    assert!(ev.contains(&Event::Died { unit: UnitId(1) }));
    assert_eq!(
        b.phase(),
        Phase::Finished(Outcome::Victory { player_hp: 30 })
    );
    assert!(b.discard().contains(&CardInstanceId(0)));
    assert_eq!(play(&mut b, 1, None, Some(1)), Err(ActionError::BattleOver));
}

#[test]
fn spark_ignores_rows() {
    let mut b = battle(&common::pad(&["spark"; 5]), &["goblin", "archer"]);
    play(&mut b, 0, None, Some(2)).unwrap();
    assert_eq!(b.unit(UnitId(2)).unwrap().hp, 1);
}

#[test]
fn blizzard_hits_all_enemies() {
    let mut b = battle(
        &["blizzard", "golem", "golem", "golem", "golem"],
        &["goblin", "archer"],
    );
    play(&mut b, 0, None, None).unwrap();
    assert_eq!(
        (b.unit(UnitId(1)).unwrap().hp, b.unit(UnitId(2)).unwrap().hp),
        (1, 2)
    );
}

#[test]
fn bow_grants_ranged_and_attack() {
    let mut b = battle(&["bow", "spark", "spark", "spark", "spark"], &["goblin"]);
    let ev = play(&mut b, 0, None, Some(0)).unwrap();
    let p = b.unit(b.player_id()).unwrap();
    assert_eq!(b.attack(p.id), 3);
    assert!(b.has_keyword(p.id, "ranged"));
    assert_eq!(p.equipment, vec![CardInstanceId(0)]);
    assert!(ev.contains(&Event::Equipped {
        card: CardInstanceId(0),
        unit: UnitId(0)
    }));
}

#[test]
fn equipment_cannot_target_enemies() {
    let mut b = battle(&common::pad(&["bow"]), &["goblin"]);
    assert_eq!(
        play(&mut b, 0, None, Some(1)),
        Err(ActionError::InvalidTarget)
    );
}

#[test]
fn defense_from_equipment_and_tokens() {
    let mut b = battle_with(
        &["shield", "squire", "guard_up", "spark", "spark"],
        &["goblin"],
        |s| {
            s.config.max_energy = 10;
        },
    );
    play(&mut b, 0, None, Some(0)).unwrap();
    assert_eq!(b.defense(b.player_id()), 2);
    play(&mut b, 1, Some(Row::Front), None).unwrap();
    let squire = unit_named(&b, "Squire").id;
    play(&mut b, 2, None, Some(squire.0)).unwrap();
    assert_eq!(b.defense(squire), 2);
}

#[test]
fn consumable_goes_to_stock_then_heals_for_free() {
    let mut b = battle_with(
        &["potion", "spark", "spark", "spark", "spark"],
        &["goblin"],
        |s| s.player.hp = 20,
    );
    let ev = play(&mut b, 0, None, None).unwrap();
    assert_eq!(b.stock(), &[CardInstanceId(0)]);
    assert_eq!(b.energy(), 2);
    assert!(ev.contains(&Event::Stocked {
        card: CardInstanceId(0),
        slot: 0
    }));
    b.apply(Action::UseStocked {
        slot: 0,
        target: None,
    })
    .unwrap();
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 25);
    assert_eq!(b.energy(), 2);
    assert!(b.stock().is_empty());
    assert!(b.discard().contains(&CardInstanceId(0)));
}

#[test]
fn healing_is_capped_at_max_hp() {
    let mut b = battle_with(
        &["potion", "spark", "spark", "spark", "spark"],
        &["goblin"],
        |s| s.player.hp = 28,
    );
    play(&mut b, 0, None, None).unwrap();
    b.apply(Action::UseStocked {
        slot: 0,
        target: None,
    })
    .unwrap();
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 30);
}

#[test]
fn stock_full_is_rejected() {
    let mut b = battle_with(&["potion", "potion"], &["goblin"], |s| {
        s.config.hand_size = 2;
        s.config.stock_slots = 1;
    });
    play(&mut b, 0, None, None).unwrap();
    assert_eq!(play(&mut b, 1, None, None), Err(ActionError::StockFull));
    assert_eq!(b.energy(), 2);
}

#[test]
fn empty_stock_slot_is_rejected() {
    let mut b = battle(&common::pad(&["spark"]), &["goblin"]);
    assert_eq!(
        b.apply(Action::UseStocked {
            slot: 0,
            target: None
        }),
        Err(ActionError::EmptyStockSlot)
    );
}

#[test]
fn meditate_gains_energy_and_draws() {
    let mut b = battle(
        &["meditate", "spark", "spark", "spark", "spark", "spark"],
        &["goblin"],
    );
    play(&mut b, 0, None, None).unwrap();
    assert_eq!(b.energy(), 4);
    assert_eq!(b.hand().len(), 5);
    assert!(b.hand().contains(&CardInstanceId(5)));
}

#[test]
fn drain_damages_and_heals_player() {
    let mut b = battle_with(
        &["drain", "spark", "spark", "spark", "spark"],
        &["slime"],
        |s| s.player.hp = 20,
    );
    play(&mut b, 0, None, Some(1)).unwrap();
    assert_eq!(b.unit(UnitId(1)).unwrap().hp, 3);
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 22);
}

#[test]
fn invalid_target_kind_is_rejected() {
    let mut b = battle(
        &common::pad(&["guard_up", "spark", "potion", "potion", "potion"]),
        &["goblin"],
    );
    assert_eq!(
        play(&mut b, 0, None, Some(1)),
        Err(ActionError::InvalidTarget)
    );
    assert_eq!(
        play(&mut b, 1, None, None),
        Err(ActionError::TargetRequired)
    );
    assert_eq!(
        play(&mut b, 1, None, Some(0)),
        Err(ActionError::InvalidTarget)
    );
    assert_eq!(
        play(&mut b, 1, None, Some(99)),
        Err(ActionError::InvalidTarget)
    );
}
