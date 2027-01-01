//! Activated abilities: listing, costs, tapping, untapping, and their own targets.

mod common;

use std::sync::Arc;

use akashic_core::{Action, ActionError, Battle, CardInstanceId, CardLibrary, Event, Row, UnitId};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

const CARDS: &str = r#"
    (id: "goblin_archer", name: "Goblin Archer", cost: 0, kind: Creature(attack: 1, hp: 2),
        text: (abilities: {"aimed_shot": (name: "Aimed Shot", text: "Deal 2 damage to an enemy unit.")})),
    (id: "wand", name: "Wand", cost: 0, kind: Equipment(),
        text: (abilities: {"zap": (name: "Zap", text: "Pay 1 energy: deal 1 damage to an enemy unit.")})),
    (id: "brawler", name: "Brawler", cost: 0, kind: Creature(attack: 1, hp: 2), keywords: [("relentless", None)],
        text: (abilities: {"shout": (name: "Shout", text: "Gain 1 energy.")})),
    (id: "picky", name: "Picky", cost: 0, kind: Creature(attack: 1, hp: 2),
        text: (abilities: {"pick": (name: "Pick", text: "Deal 1 damage to a weak enemy.")})),"#;

const SCRIPTS: [(&str, &str); 5] = [
    (
        "cards/goblin_archer",
        r#"return { abilities = { aimed_shot = { target = "enemy_unit",
        run = function(ctx, self, target) ctx:damage(target, 2) end } } }"#,
    ),
    (
        "cards/wand",
        r#"return { abilities = { zap = { target = "enemy_unit", cost = { energy = 1 },
        run = function(ctx, self, target) ctx:damage(target, 1) end } } }"#,
    ),
    (
        "cards/brawler",
        "return { abilities = { shout = { run = function(ctx, self) ctx:gain_energy(1) end } } }",
    ),
    (
        "cards/picky",
        r#"return { abilities = { pick = { target = "enemy_unit",
        filter = function(ctx, self, candidate) return ctx:hp(candidate) <= 3 end,
        run = function(ctx, self, target) ctx:damage(target, 1) end } } }"#,
    ),
    (
        "keywords/relentless",
        r#"return { can_attack = function(ctx, self, n, value) return value or ctx:row(self) == "front" end }"#,
    ),
];

fn library() -> Arc<CardLibrary> {
    let keywords =
        r#"(id: "relentless", name: "Relentless", text: "May attack after activating."),"#;
    let sources = common::sources(
        &with(common::CARDS, CARDS),
        common::MONSTERS,
        keywords,
        &SCRIPTS,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(deck: &[&str], enemies: &[&str]) -> Battle {
    Battle::new(library(), common::setup(deck, enemies)).expect("valid setup")
}

/// Plays hand card `card` into the front row; `ready` clears summoning sickness.
fn summon(b: &mut Battle, card: u32, ready: bool) -> UnitId {
    let events = common::play(b, card, Some(Row::Front), None).unwrap();
    if ready {
        b.debug_clear_summoning_sickness();
    }
    events
        .iter()
        .find_map(|e| {
            if let Event::Summoned { unit, .. } = e {
                Some(*unit)
            } else {
                None
            }
        })
        .unwrap()
}

fn activate(unit: UnitId, source: Option<u32>, ability: &str, target: Option<u32>) -> Action {
    Action::Activate {
        unit,
        source: source.map(CardInstanceId),
        ability: ability.to_string(),
        target: target.map(UnitId),
    }
}

fn activations(b: &Battle, unit: UnitId) -> Vec<Action> {
    b.legal_actions()
        .into_iter()
        .filter(|a| matches!(a, Action::Activate { unit: u, .. } if *u == unit))
        .collect()
}

#[test]
fn activation_taps_and_runs() {
    let mut b = battle(&common::pad(&["goblin_archer"]), &["slime"]);
    let archer = summon(&mut b, 0, true);
    let events = b
        .apply(activate(archer, None, "aimed_shot", Some(1)))
        .unwrap();
    assert!(events.contains(&Event::Activated {
        unit: archer,
        ability: "aimed_shot".into()
    }));
    assert_eq!(b.unit(UnitId(1)).unwrap().hp, 5 - 2);
    assert!(b.unit(archer).unwrap().tapped);
}

#[test]
fn tapped_unit_cannot_attack_or_activate() {
    let mut b = battle(&common::pad(&["goblin_archer"]), &["slime"]);
    let archer = summon(&mut b, 0, true);
    b.apply(activate(archer, None, "aimed_shot", Some(1)))
        .unwrap();
    assert!(!b.attack_options().iter().any(|(u, _)| *u == archer));
    assert!(activations(&b, archer).is_empty());
    assert_eq!(
        b.apply(activate(archer, None, "aimed_shot", Some(1))),
        Err(ActionError::CannotActivate)
    );
}

#[test]
fn summoning_sick_unit_cannot_activate() {
    let mut b = battle(&common::pad(&["goblin_archer"]), &["slime"]);
    let archer = summon(&mut b, 0, false);
    assert!(activations(&b, archer).is_empty());
    assert_eq!(
        b.apply(activate(archer, None, "aimed_shot", Some(1))),
        Err(ActionError::CannotActivate)
    );
}

#[test]
fn units_untap_next_turn() {
    // The enemy archer shoots the player, so the goblin archer survives the round.
    let mut b = battle(&common::pad(&["goblin_archer"]), &["archer"]);
    let archer = summon(&mut b, 0, true);
    b.apply(activate(archer, None, "aimed_shot", Some(1)))
        .unwrap();
    b.apply(Action::DeclareAttacks(vec![])).unwrap();
    assert!(!b.unit(archer).unwrap().tapped);
}

#[test]
fn equipment_abilities_are_listed_with_their_source() {
    let mut b = battle(&common::pad(&["goblin_archer", "wand"]), &["slime"]);
    let archer = summon(&mut b, 0, true);
    common::play(&mut b, 1, None, Some(archer.0)).unwrap();
    let listed: Vec<(Option<CardInstanceId>, String)> = b
        .abilities(archer)
        .into_iter()
        .map(|a| (a.source, a.id))
        .collect();
    assert_eq!(
        listed,
        vec![
            (None, "aimed_shot".to_string()),
            (Some(CardInstanceId(1)), "zap".to_string())
        ]
    );
    assert_eq!(b.abilities(archer)[0].name, "Aimed Shot");
    assert!(activations(&b, archer).contains(&activate(archer, Some(1), "zap", Some(1))));
}

#[test]
fn energy_cost_is_checked_and_paid() {
    let mut b = battle(&common::pad(&["goblin_archer", "wand"]), &["slime"]);
    let archer = summon(&mut b, 0, true);
    common::play(&mut b, 1, None, Some(archer.0)).unwrap();
    assert_eq!(b.energy(), 3);
    b.apply(activate(archer, Some(1), "zap", Some(1))).unwrap();
    assert_eq!(b.energy(), 2);

    let mut b = Battle::new(library(), {
        let mut s = common::setup(&common::pad(&["goblin_archer", "wand"]), &["slime"]);
        s.config.max_energy = 0;
        s
    })
    .unwrap();
    let archer = summon(&mut b, 0, true);
    common::play(&mut b, 1, None, Some(archer.0)).unwrap();
    assert!(!b.can_activate(archer, Some(CardInstanceId(1)), "zap"));
    assert_eq!(
        b.apply(activate(archer, Some(1), "zap", Some(1))),
        Err(ActionError::CannotActivate)
    );
}

#[test]
fn unknown_ability_is_rejected() {
    let mut b = battle(&common::pad(&["goblin_archer"]), &["slime"]);
    let archer = summon(&mut b, 0, true);
    assert_eq!(
        b.apply(activate(archer, None, "fireball", Some(1))),
        Err(ActionError::UnknownAbility)
    );
}

#[test]
fn keyword_can_allow_attacking_after_activation() {
    let mut b = battle(&common::pad(&["brawler"]), &["slime"]);
    let brawler = summon(&mut b, 0, true);
    b.apply(activate(brawler, None, "shout", None)).unwrap();
    assert!(b.unit(brawler).unwrap().tapped);
    assert!(b.attack_options().iter().any(|(u, _)| *u == brawler));
}

#[test]
fn every_listed_activation_is_accepted() {
    let mut b = battle(
        &common::pad(&["goblin_archer", "wand", "brawler"]),
        &["slime", "goblin"],
    );
    let archer = summon(&mut b, 0, true);
    common::play(&mut b, 1, None, Some(archer.0)).unwrap();
    summon(&mut b, 2, true);
    let listed: Vec<Action> = b
        .legal_actions()
        .into_iter()
        .filter(|a| matches!(a, Action::Activate { .. }))
        .collect();
    assert!(listed.len() >= 5, "{listed:?}");
    for a in listed {
        b.clone()
            .apply(a.clone())
            .unwrap_or_else(|e| panic!("{a:?} rejected: {e}"));
    }
}

#[test]
fn ability_filter_limits_targets() {
    let mut b = battle(&common::pad(&["picky"]), &["goblin", "slime"]);
    let picky = summon(&mut b, 0, true);
    let targets: Vec<Option<UnitId>> = activations(&b, picky)
        .into_iter()
        .filter_map(|a| {
            if let Action::Activate { target, .. } = a {
                Some(target)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(targets, vec![Some(UnitId(1))]);
    assert_eq!(
        b.apply(activate(picky, None, "pick", Some(2))),
        Err(ActionError::InvalidTarget)
    );
}
