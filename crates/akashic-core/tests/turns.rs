mod common;

use akashic_core::{
    Action, ActionError, CardInstanceId, Intent, IntentTarget, Outcome, Phase, Row, Token, UnitId,
};
use common::{battle, battle_with, play, unit_named};

fn end_turn(b: &mut akashic_core::Battle) -> Vec<akashic_core::Event> {
    b.apply(Action::DeclareAttacks(vec![])).unwrap()
}

#[test]
fn hand_is_discarded_and_redrawn() {
    let mut b = battle(&common::pad(&["spark"; 10]), &["slime"]);
    end_turn(&mut b);
    assert_eq!(b.turn(), 2);
    assert_eq!(
        b.hand(),
        &(5..10).map(CardInstanceId).collect::<Vec<_>>()[..]
    );
    assert_eq!(
        b.discard(),
        &(0..5).map(CardInstanceId).collect::<Vec<_>>()[..]
    );
}

#[test]
fn goblin_hits_exposed_player() {
    let mut b = battle(&common::pad(&["spark"; 10]), &["goblin"]);
    end_turn(&mut b);
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 27);
}

#[test]
fn front_creature_protects_player() {
    let mut deck = vec!["golem"];
    deck.extend(["spark"; 9]);
    let mut b = battle(&deck, &["slime"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    end_turn(&mut b);
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 30);
    assert!(b.units().all(|u| u.name != "Golem"));
    assert!(b.discard().contains(&CardInstanceId(0)));
}

#[test]
fn archer_prefers_player_over_front() {
    let mut b = battle(
        &["golem", "spark", "spark", "spark", "spark", "spark"],
        &["archer"],
    );
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    end_turn(&mut b);
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 28);
    assert_eq!(unit_named(&b, "Golem").hp, 5);
}

#[test]
fn turtle_cycles_intents() {
    let mut b = battle(&common::pad(&["spark"; 10]), &["turtle"]);
    assert_eq!(
        b.intent(UnitId(1)),
        Some(&Intent::AddToken {
            token: Token::Defense(1),
            to: IntentTarget::SelfUnit
        })
    );
    end_turn(&mut b);
    assert_eq!(b.defense(UnitId(1)), 1);
    assert_eq!(b.intent(UnitId(1)), Some(&Intent::Attack { damage: 4 }));
    end_turn(&mut b);
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 26);
    assert!(matches!(b.intent(UnitId(1)), Some(Intent::AddToken { .. })));
}

#[test]
fn defense_reduces_effect_damage() {
    let mut b = battle(&common::pad(&["spark"; 10]), &["turtle"]);
    end_turn(&mut b);
    play(&mut b, 5, None, Some(1)).unwrap();
    assert_eq!(b.unit(UnitId(1)).unwrap().hp, 8);
}

#[test]
fn upkeep_reduces_energy() {
    let mut b = battle(
        &["lord", "spark", "spark", "spark", "spark", "spark", "spark"],
        &["turtle"],
    );
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    end_turn(&mut b);
    assert_eq!(b.energy(), 2);
}

#[test]
fn upkeep_of_several_creatures_adds_up() {
    let mut b = battle_with(
        &["lord", "lord", "spark", "spark", "spark", "spark"],
        &["turtle"],
        |s| {
            s.config.max_energy = 4;
        },
    );
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    play(&mut b, 1, Some(Row::Front), None).unwrap();
    end_turn(&mut b);
    assert_eq!(b.energy(), 2);
}

#[test]
fn player_death_is_defeat_even_if_enemies_die() {
    let mut b = battle_with(&["spark"; 5], &["glass_turtle"], |s| {
        s.player.hp = 2;
        s.player.row = Row::Front;
    });
    b.apply(Action::DeclareAttacks(vec![akashic_core::AttackDecl {
        attacker: UnitId(0),
        target: UnitId(1),
    }]))
    .unwrap();
    assert_eq!(b.phase(), Phase::Finished(Outcome::Defeat));
    assert_eq!(
        b.apply(Action::DeclareAttacks(vec![])),
        Err(ActionError::BattleOver)
    );
}

#[test]
fn monster_turn_can_kill_the_player() {
    let mut b = battle_with(&["spark"; 5], &["slime"], |s| s.player.hp = 6);
    end_turn(&mut b);
    assert_eq!(b.phase(), Phase::Finished(Outcome::Defeat));
}

#[test]
fn summoning_sickness_clears_next_turn() {
    let mut b = battle(
        &["golem", "spark", "spark", "spark", "spark", "spark"],
        &["turtle"],
    );
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let golem = unit_named(&b, "Golem").id;
    assert!(!b.can_attack(golem));
    end_turn(&mut b);
    assert!(b.can_attack(golem));
}
