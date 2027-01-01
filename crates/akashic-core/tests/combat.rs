mod common;

use akashic_core::{Action, ActionError, AttackDecl, Battle, Event, Row, UnitId};
use common::{battle_with, play, unit_named};

fn decl(attacker: UnitId, target: UnitId) -> AttackDecl {
    AttackDecl { attacker, target }
}

/// Summons each creature card (by hand index order) into the front row and makes them ready.
fn ready_front(b: &mut Battle, cards: &[u32]) -> Vec<UnitId> {
    let ids = cards
        .iter()
        .map(|&c| {
            let ev = play(b, c, Some(Row::Front), None).unwrap();
            ev.iter()
                .find_map(|e| {
                    if let Event::Summoned { unit, .. } = e {
                        Some(*unit)
                    } else {
                        None
                    }
                })
                .unwrap()
        })
        .collect();
    b.debug_clear_summoning_sickness();
    ids
}

fn snapshot(b: &Battle) -> String {
    let units: Vec<_> = b
        .units()
        .map(|u| (u.id, u.hp, u.row, u.summoning_sick))
        .collect();
    format!("{units:?} {:?} {} {:?}", b.hand(), b.energy(), b.discard())
}

#[test]
fn back_row_non_ranged_cannot_attack() {
    let b = common::battle(&common::pad(&["spark"; 5]), &["goblin"]);
    assert!(!b.can_attack(b.player_id()));
    assert!(b.attack_options().is_empty());
}

#[test]
fn front_row_shields_back_row_until_empty() {
    let mut b = battle_with(&["spark"; 5], &["goblin", "archer"], |s| {
        s.player.row = Row::Front
    });
    assert_eq!(b.attackable_targets(b.player_id()), vec![UnitId(1)]);
    play(&mut b, 0, None, Some(1)).unwrap();
    assert_eq!(b.attackable_targets(b.player_id()), vec![UnitId(2)]);
}

#[test]
fn ranged_reaches_back_row() {
    let mut b = common::battle(&common::pad(&["bow"]), &["goblin", "archer"]);
    play(&mut b, 0, None, Some(0)).unwrap();
    assert!(b.can_attack(b.player_id()));
    assert_eq!(
        b.attackable_targets(b.player_id()),
        vec![UnitId(1), UnitId(2)]
    );
}

#[test]
fn summoning_sick_creature_cannot_attack() {
    let mut b = common::battle(&common::pad(&["golem"]), &["goblin"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let golem = unit_named(&b, "Golem").id;
    assert!(!b.can_attack(golem));
    assert!(b.attack_options().iter().all(|(a, _)| *a != golem));
}

#[test]
fn focus_fire_overkill_is_lost() {
    let mut b = battle_with(&["golem", "golem"], &["goblin", "slime"], |s| {
        s.config.hand_size = 2;
        s.config.max_energy = 10
    });
    let g = ready_front(&mut b, &[0, 1]);
    let ev = b
        .apply(Action::DeclareAttacks(vec![
            decl(g[0], UnitId(1)),
            decl(g[1], UnitId(1)),
        ]))
        .unwrap();
    assert!(b.unit(UnitId(1)).is_none());
    assert_eq!(b.unit(UnitId(2)).unwrap().hp, 5);
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, Event::Attacked { attacker, .. } if g.contains(attacker)))
            .count(),
        2
    );
    assert!(ev.contains(&Event::Died { unit: UnitId(1) }));
}

#[test]
fn damage_is_simultaneous_with_counter() {
    let mut b = battle_with(&["golem"], &["turtle"], |s| {
        s.config.hand_size = 1;
        s.config.max_energy = 10;
    });
    let g = ready_front(&mut b, &[0]);
    let ev = b
        .apply(Action::DeclareAttacks(vec![decl(g[0], UnitId(1))]))
        .unwrap();
    assert!(ev.contains(&Event::Damaged {
        unit: UnitId(1),
        amount: 3
    }));
    assert!(ev.contains(&Event::Damaged {
        unit: g[0],
        amount: 2
    }));
}

#[test]
fn invalid_declarations_are_rejected_without_change() {
    let mut b = battle_with(&["golem", "squire"], &["goblin", "archer"], |s| {
        s.config.hand_size = 2;
        s.config.max_energy = 10
    });
    let g = ready_front(&mut b, &[0]);
    play(&mut b, 1, Some(Row::Front), None).unwrap();
    let squire = unit_named(&b, "Squire").id;
    let before = snapshot(&b);
    let cases = [
        (
            vec![decl(g[0], UnitId(1)), decl(g[0], UnitId(1))],
            ActionError::DuplicateAttacker(g[0]),
        ),
        (
            vec![decl(squire, UnitId(1))],
            ActionError::InvalidAttacker(squire),
        ),
        (
            vec![decl(UnitId(0), UnitId(1))],
            ActionError::InvalidAttacker(UnitId(0)),
        ),
        (
            vec![decl(g[0], squire)],
            ActionError::UnreachableTarget {
                attacker: g[0],
                target: squire,
            },
        ),
        (
            vec![decl(g[0], UnitId(2))],
            ActionError::UnreachableTarget {
                attacker: g[0],
                target: UnitId(2),
            },
        ),
        (
            vec![decl(g[0], UnitId(99))],
            ActionError::UnreachableTarget {
                attacker: g[0],
                target: UnitId(99),
            },
        ),
        (
            vec![decl(UnitId(1), UnitId(0))],
            ActionError::InvalidAttacker(UnitId(1)),
        ),
    ];
    for (decls, err) in cases {
        assert_eq!(b.apply(Action::DeclareAttacks(decls)), Err(err));
        assert_eq!(snapshot(&b), before);
    }
}

#[test]
fn auto_plan_avoids_overkill() {
    let mut b = battle_with(&["golem", "golem"], &["goblin", "slime"], |s| {
        s.config.hand_size = 2;
        s.config.max_energy = 10
    });
    ready_front(&mut b, &[0, 1]);
    let plan = b.auto_attack_plan();
    assert_eq!(plan.len(), 2);
    assert_ne!(plan[0].target, plan[1].target);
}

#[test]
fn auto_plan_covers_every_attacker() {
    let mut b = battle_with(&["golem", "golem", "squire"], &["goblin", "slime"], |s| {
        s.config.hand_size = 3;
        s.config.max_energy = 10
    });
    ready_front(&mut b, &[0, 1, 2]);
    assert_eq!(b.auto_attack_plan().len(), 3);
}
