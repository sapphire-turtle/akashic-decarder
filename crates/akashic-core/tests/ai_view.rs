mod common;

use std::sync::Arc;

use akashic_core::{Action, Battle, CardLibrary, Row, render_text};
use common::{battle, battle_with, play};

#[test]
fn legal_actions_are_all_accepted() {
    let mut b = battle_with(
        &["golem", "spark", "bow", "potion", "guard_up", "squire"],
        &["goblin", "archer"],
        |s| {
            s.config.max_energy = 10;
            s.player.row = Row::Front;
        },
    );
    play(&mut b, 3, None, None).unwrap(); // potion into stock
    let actions = b.legal_actions();
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::UseStocked { .. }))
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::DeclareAttacks(d) if !d.is_empty()))
    );
    for a in actions {
        assert!(b.clone().apply(a.clone()).is_ok(), "{a:?}");
    }
}

#[test]
fn legal_actions_respect_row_caps() {
    let b = battle_with(&["golem"], &["goblin"], |s| {
        s.config.hand_size = 1;
        s.config.front_cap = 1;
        s.player.row = Row::Front;
    });
    let actions = b.legal_actions();
    assert!(!actions.iter().any(|a| matches!(
        a,
        Action::PlayCard {
            row: Some(Row::Front),
            ..
        }
    )));
    assert!(actions.iter().any(|a| matches!(
        a,
        Action::PlayCard {
            row: Some(Row::Back),
            ..
        }
    )));
}

#[test]
fn legal_actions_skip_unaffordable_cards() {
    let b = battle_with(&["golem"], &["goblin"], |s| {
        s.config.hand_size = 1;
        s.config.max_energy = 1;
    });
    assert!(
        !b.legal_actions()
            .iter()
            .any(|a| matches!(a, Action::PlayCard { .. }))
    );
}

#[test]
fn ending_the_turn_is_always_legal() {
    let b = battle(&common::pad(&["spark"]), &["goblin"]);
    assert!(b.legal_actions().contains(&Action::DeclareAttacks(vec![])));
}

#[test]
fn finished_battle_has_no_actions() {
    let mut b = battle(&common::pad(&["spark"]), &["goblin"]);
    play(&mut b, 0, None, Some(1)).unwrap();
    assert!(b.legal_actions().is_empty());
}

#[test]
fn render_shows_state_but_not_flavor() {
    let cards = common::CARDS.replace(
        r#"(id: "spark", name: "Spark", cost: 1,"#,
        r#"(id: "spark", name: "Spark", cost: 1, flavor: Some("SECRET-FLAVOR"),"#,
    );
    let lib =
        Arc::new(CardLibrary::load(&common::sources(&cards, common::MONSTERS, "", &[])).unwrap());
    let b = Battle::new(lib, common::setup(&common::pad(&["spark"; 5]), &["goblin"])).unwrap();
    let t = render_text(&b);
    for s in [
        "Energy: 3/3",
        "[U1] goblin HP 3/3",
        "intent: attack 3",
        "[C0] Spark (cost 1)",
        "target enemy unit",
    ] {
        assert!(t.contains(s), "missing {s:?} in\n{t}");
    }
    assert!(!t.contains("SECRET-FLAVOR"));
}

#[test]
fn render_hides_deck_order() {
    let deck = [
        "spark", "golem", "bow", "potion", "drain", "squire", "shield",
    ];
    let deck_line = |seed| {
        let mut s = common::setup(&deck, &["goblin"]);
        s.shuffle_deck = true;
        s.seed = seed;
        let t = render_text(&Battle::new(common::library(), s).unwrap());
        t.lines()
            .find(|l| l.starts_with("Deck list"))
            .unwrap()
            .to_string()
    };
    assert_eq!(deck_line(1), deck_line(2));
}
