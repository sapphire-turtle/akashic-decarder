mod common;

use akashic_core::{Action, Event, Row, UnitId, render_text};
use common::{battle_with, play};

#[test]
fn auto_plan_does_not_suicide_player_into_counter() {
    let b = battle_with(&["spark"; 5], &["glass_turtle"], |s| {
        s.player.hp = 2;
        s.player.row = Row::Front;
    });
    assert!(b.auto_attack_plan().is_empty());
}

#[test]
fn auto_plan_does_not_suicide_creature_into_counter() {
    let mut b = battle_with(&["squire"], &["turtle"], |s| {
        s.config.hand_size = 1;
        s.config.max_energy = 10;
    });
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    b.debug_clear_summoning_sickness();
    // squire HP 2 vs turtle Counter ATK 2
    assert!(b.auto_attack_plan().is_empty());
}

#[test]
fn auto_plan_skips_attackers_when_every_target_is_doomed() {
    let mut b = battle_with(&["golem", "golem"], &["goblin"], |s| {
        s.config.hand_size = 2;
        s.config.max_energy = 10;
    });
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    play(&mut b, 1, Some(Row::Front), None).unwrap();
    b.debug_clear_summoning_sickness();
    assert_eq!(b.auto_attack_plan().len(), 1);
}

#[test]
fn telegraphed_attack_includes_attack_tokens() {
    let mut b = common::battle(&common::pad(&["spark"; 10]), &["brute"]);
    let ev = b.apply(Action::DeclareAttacks(vec![])).unwrap();
    assert_eq!(b.intent_damage(UnitId(1)), Some(5));
    assert!(
        render_text(&b).contains("intent: attack 5"),
        "{}",
        render_text(&b)
    );
    assert!(ev.iter().any(|e| matches!(
        e,
        Event::IntentTelegraphed {
            unit: UnitId(1),
            ..
        }
    )));
    b.apply(Action::DeclareAttacks(vec![])).unwrap();
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 25);
}

#[test]
fn render_shows_monster_attack() {
    let b = common::battle(&common::pad(&["spark"; 5]), &["goblin", "turtle"]);
    let t = render_text(&b);
    assert!(t.contains("[U1] goblin HP 3/3 ATK "), "{t}");
    assert!(t.contains("[U2] turtle HP 10/10 ATK 2"), "{t}");
}

#[test]
fn render_lists_who_can_attack_whom() {
    let b = battle_with(&["spark"; 5], &["goblin", "archer"], |s| {
        s.player.row = Row::Front
    });
    let t = render_text(&b);
    assert!(
        t.contains("[U0] player HP 30/30 ATK 2 | can attack: U1"),
        "{t}"
    );
}
