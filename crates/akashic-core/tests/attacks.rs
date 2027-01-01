//! Attack resolution through hooks: `on_attacked` may add hits (Counter, Thorns), scripts that
//! fail are rolled back, and the auto plan tries hits on a clone.

mod common;

use std::sync::Arc;

use akashic_core::{
    Action, AttackDecl, Battle, BattleSetup, CardLibrary, Event, Row, UnitId, render_text,
};

const THORNS: &str =
    "return { on_attacked = function(ctx, self, n, attacker) ctx:add_hit(self, attacker, n) end }";

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

fn monster(id: &str, keyword: &str) -> String {
    format!(
        r#"(id: "{id}", name: "{id}", hp: 10, row: Front, keywords: [{keyword}], target_rule: First, intents: [Attack(damage: 1)]),"#
    )
}

/// The test library plus keywords `thorns` (param), `buggy` and `grudge`, monsters `spiky2`,
/// `spiky3`, `spiky5`, `buggy` and `grudge`, and the equipment `thorn_mail` (thorns 2).
fn library() -> Arc<CardLibrary> {
    let keywords = r#"(id: "thorns", name: "Thorns", param: Some("n"), text: "Thorns {n}."),
        (id: "buggy", name: "Buggy", text: "Buggy."),
        (id: "grudge", name: "Grudge", text: "Grudge."),"#;
    let monsters = [
        monster("spiky2", r#"("thorns", Some(2))"#),
        monster("spiky3", r#"("thorns", Some(3))"#),
        monster("spiky5", r#"("thorns", Some(5))"#),
        monster("buggy", r#"("buggy", None)"#),
        monster("grudge", r#"("grudge", None)"#),
    ]
    .concat();
    let cards = r#"(id: "thorn_mail", name: "Thorn Mail", cost: 0, kind: Equipment(), keywords: [("thorns", Some(2))]),"#;
    let scripts = [
        ("keywords/thorns", THORNS),
        (
            "keywords/buggy",
            r#"return { on_attacked = function(ctx, self, n, attacker) ctx:add_hit(self, attacker, 3) error("boom") end }"#,
        ),
        (
            "keywords/grudge",
            "return { on_damaged = function(ctx, self, n, source, amount) ctx:add_hit(self, source, 1) end }",
        ),
    ];
    let sources = common::sources(
        &with(common::CARDS, cards),
        &with(common::MONSTERS, &monsters),
        keywords,
        &scripts,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(setup: BattleSetup) -> Battle {
    Battle::new(library(), setup).expect("valid setup")
}

/// Plays the hand card `card` as a creature in the front row, ready to attack.
fn ready_creature(b: &mut Battle, card: u32) -> UnitId {
    let events = common::play(b, card, Some(Row::Front), None).unwrap();
    b.debug_clear_summoning_sickness();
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

fn attack(b: &mut Battle, attacker: UnitId, target: UnitId) -> Vec<Event> {
    b.apply(Action::DeclareAttacks(vec![AttackDecl {
        attacker,
        target,
    }]))
    .unwrap()
}

fn damaged(events: &[Event], unit: UnitId) -> Vec<u32> {
    events
        .iter()
        .filter_map(|e| {
            if let Event::Damaged { unit: u, amount } = e {
                (*u == unit).then_some(*amount)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn mod_thorns_strikes_back() {
    let mut b = battle(common::setup(&common::pad(&["golem"]), &["spiky2"]));
    let golem = ready_creature(&mut b, 0);
    let events = attack(&mut b, golem, UnitId(1));
    assert_eq!(damaged(&events, golem).first(), Some(&2));
    assert_eq!(damaged(&events, UnitId(1)).first(), Some(&3));
}

#[test]
fn added_hits_do_not_trigger_on_attacked() {
    let mut setup = common::setup(&common::pad(&["thorn_mail"]), &["spiky3"]);
    setup.player.row = Row::Front;
    let mut b = battle(setup);
    common::play(&mut b, 0, None, Some(0)).unwrap();
    let player = b.player_id();
    let events = attack(&mut b, player, UnitId(1));
    let batch: Vec<Event> = events
        .iter()
        .take_while(|e| !matches!(e, Event::HandDiscarded(_)))
        .cloned()
        .collect();
    assert_eq!(damaged(&batch, player), vec![3]);
    assert_eq!(damaged(&batch, UnitId(1)), vec![2]);
}

#[test]
fn auto_plan_avoids_mod_thorns() {
    let mut b = battle(common::setup(&common::pad(&["squire"]), &["spiky5"]));
    ready_creature(&mut b, 0);
    assert!(b.auto_attack_plan().is_empty());
}

#[test]
fn auto_plan_leaves_the_battle_unchanged() {
    let mut setup = common::setup(&common::pad(&["squire"; 7]), &["spiky2", "goblin"]);
    setup.shuffle_deck = true;
    let mut b = battle(setup);
    let card = b.hand()[0].0;
    ready_creature(&mut b, card);
    let mut before = b.clone();
    let text = render_text(&b);
    let first = b.legal_actions();
    assert_eq!(b.legal_actions(), first);
    assert_eq!(render_text(&b), text);
    let end = Action::DeclareAttacks(vec![]);
    assert_eq!(before.apply(end.clone()), b.apply(end));
}

#[test]
fn script_error_rolls_back_the_hook() {
    let mut b = battle(common::setup(&common::pad(&["golem"]), &["buggy"]));
    let golem = ready_creature(&mut b, 0);
    let events = attack(&mut b, golem, UnitId(1));
    let events: Vec<Event> = events
        .into_iter()
        .take_while(|e| !matches!(e, Event::HandDiscarded(_)))
        .collect();
    assert!(
        damaged(&events, golem).is_empty(),
        "no strike-back: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ScriptError { message, .. } if message.contains("boom")))
    );
    assert_eq!(damaged(&events, UnitId(1)), vec![3]);
}

#[test]
fn add_hit_outside_attack_is_an_error() {
    let mut b = battle(common::setup(&common::pad(&["golem"]), &["grudge"]));
    let golem = ready_creature(&mut b, 0);
    let events = attack(&mut b, golem, UnitId(1));
    assert!(
        events.iter().any(
            |e| matches!(e, Event::ScriptError { message, .. } if message.contains("add_hit"))
        ),
        "{events:?}"
    );
}
