//! Card effects written in Lua: `on_play`, targets and filters, value rules, randomness,
//! per-instance memory, modes, and the trigger depth limit.

mod common;

use std::sync::Arc;

use akashic_core::{
    Action, ActionError, Battle, CardInstanceId, CardLibrary, Event, Phase, Row, UnitId,
};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

fn spell(id: &str) -> String {
    format!(r#"(id: "{id}", name: "{id}", cost: 0, kind: Phenomenon),"#)
}

fn on_target(body: &str) -> String {
    format!(
        r#"return {{ target = "enemy_unit", on_play = function(ctx, self, target) {body} end }}"#
    )
}

/// The test library plus monsters `dummy` (20 HP) and `echo` (100 HP, keyword `echo`),
/// keyword `meddle`, and the given cards and scripts.
fn library(cards: &str, scripts: &[(&str, &str)]) -> Arc<CardLibrary> {
    let monsters = r#"(id: "dummy", name: "dummy", hp: 20, row: Front, target_rule: First, intents: [Attack(damage: 1)]),
        (id: "echo", name: "echo", hp: 100, row: Front, keywords: [("echo", None)], target_rule: First, intents: [Attack(damage: 1)]),"#;
    let keywords = r#"(id: "echo", name: "Echo", text: "Echo."), (id: "meddle", name: "Meddle", text: "Meddle."),"#;
    let mut all = vec![
        (
            "keywords/echo",
            "return { on_damaged = function(ctx, self, n, source, amount) ctx:damage(self, 1) end }",
        ),
        (
            "keywords/meddle",
            "return { can_attack = function(ctx, self, n, value) ctx:damage(self, 1) return false end }",
        ),
    ];
    all.extend_from_slice(scripts);
    let sources = common::sources(
        &with(common::CARDS, cards),
        &with(common::MONSTERS, monsters),
        keywords,
        &all,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(lib: &Arc<CardLibrary>, deck: &[&str], enemies: &[&str], seed: u64) -> Battle {
    battle_with_hand(lib, deck, enemies, seed, 5)
}

/// As `battle`, with the opening hand held to `hand_size` so a short deck is still a legal one.
fn battle_with_hand(
    lib: &Arc<CardLibrary>,
    deck: &[&str],
    enemies: &[&str],
    seed: u64,
    hand_size: usize,
) -> Battle {
    let mut setup = common::setup(&common::pad(deck), enemies);
    setup.config.hand_size = hand_size;
    setup.seed = seed;
    Battle::new(lib.clone(), setup).expect("valid setup")
}

fn script_error(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::ScriptError { .. }))
}

fn damaged(events: &[Event]) -> Vec<(UnitId, u32)> {
    events
        .iter()
        .filter_map(|e| {
            if let Event::Damaged { unit, amount } = e {
                Some((*unit, *amount))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn filter_limits_targets() {
    let script = r#"return { target = "enemy_unit",
        filter = function(ctx, self, candidate) return ctx:hp(candidate) <= 3 end,
        on_play = function(ctx, self, target) ctx:damage(target, 1) end }"#;
    let lib = library(&spell("snipe"), &[("cards/snipe", script)]);
    // A one-card deck cannot be drawn to five, so the hand_size is lowered to match it.
    let mut b = battle_with_hand(&lib, &["snipe"], &["goblin", "slime"], 1, 1);
    let targets: Vec<Option<UnitId>> = b
        .legal_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::PlayCard { target, .. } = a {
                Some(target)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(targets, vec![Some(UnitId(1))]);
    assert_eq!(
        common::play(&mut b, 0, None, Some(2)),
        Err(ActionError::InvalidTarget)
    );
}

#[test]
fn float_amount_is_a_script_error() {
    let lib = library(
        r#"(id: "flop", name: "flop", cost: 1, kind: Phenomenon),"#,
        &[("cards/flop", &on_target("ctx:damage(target, 1.5)"))],
    );
    let mut b = battle(&lib, &["flop"], &["dummy"], 1);
    let events = common::play(&mut b, 0, None, Some(1)).unwrap();
    assert!(script_error(&events), "{events:?}");
    assert!(damaged(&events).is_empty());
    assert_eq!(b.discard(), &[CardInstanceId(0)]);
    assert_eq!(b.energy(), 2);
}

#[test]
fn negative_amount_is_a_script_error() {
    let lib = library(
        &spell("neg"),
        &[("cards/neg", &on_target("ctx:damage(target, -1)"))],
    );
    let mut b = battle(&lib, &["neg"], &["dummy"], 1);
    assert!(script_error(
        &common::play(&mut b, 0, None, Some(1)).unwrap()
    ));
}

#[test]
fn bad_unit_id_is_a_script_error() {
    let lib = library(
        &spell("lost"),
        &[("cards/lost", &on_target("ctx:damage(999, 1)"))],
    );
    let mut b = battle(&lib, &["lost"], &["dummy"], 1);
    assert!(script_error(
        &common::play(&mut b, 0, None, Some(1)).unwrap()
    ));
}

#[test]
fn random_is_seeded() {
    let lib = library(
        &spell("dice"),
        &[(
            "cards/dice",
            &on_target("ctx:damage(target, ctx:random(6))"),
        )],
    );
    let hp_after = |seed| {
        let mut b = battle(&lib, &["dice"], &["dummy"], seed);
        common::play(&mut b, 0, None, Some(1)).unwrap();
        b.unit(UnitId(1)).unwrap().hp
    };
    assert_eq!(hp_after(7), hp_after(7));
    let results: std::collections::HashSet<u32> = (0..20).map(hp_after).collect();
    assert!(results.len() >= 2, "{results:?}");
    assert!(
        results.iter().all(|hp| (14..=19).contains(hp)),
        "{results:?}"
    );
}

#[test]
fn memory_is_per_battle_and_clones() {
    let body =
        r#"ctx:set(self, "n", ctx:get(self, "n") + 1) ctx:damage(target, ctx:get(self, "n"))"#;
    let lib = library(&spell("count"), &[("cards/count", &on_target(body))]);
    let mut b = battle(&lib, &["count", "count"], &["dummy"], 1);
    assert_eq!(
        damaged(&common::play(&mut b, 0, None, Some(1)).unwrap()),
        vec![(UnitId(1), 1)]
    );
    let mut clone = b.clone();
    assert_eq!(
        damaged(&common::play(&mut b, 1, None, Some(1)).unwrap()),
        vec![(UnitId(1), 2)]
    );
    assert_eq!(
        damaged(&common::play(&mut clone, 1, None, Some(1)).unwrap()),
        vec![(UnitId(1), 2)]
    );
    let mut fresh = battle(&lib, &["count", "count"], &["dummy"], 1);
    assert_eq!(
        damaged(&common::play(&mut fresh, 0, None, Some(1)).unwrap()),
        vec![(UnitId(1), 1)]
    );
}

#[test]
fn queries_cannot_act() {
    let card = r#"(id: "busy", name: "Busy", cost: 0, kind: Creature(attack: 1, hp: 3), keywords: [("meddle", None)]),"#;
    let lib = library(card, &[]);
    let mut b = battle(&lib, &["busy"], &["dummy"], 1);
    common::play(&mut b, 0, Some(Row::Front), None).unwrap();
    b.debug_clear_summoning_sickness();
    let unit = UnitId(2);
    assert!(b.can_attack(unit), "the failed hook keeps the base value");
    assert_eq!(b.unit(unit).unwrap().hp, 3);
    assert!(
        lib.diagnostics().iter().any(|d| d.contains("rule query")),
        "{:?}",
        lib.diagnostics()
    );
}

#[test]
fn trigger_depth_is_limited() {
    let lib = library("", &[]);
    let mut b = battle(&lib, &["spark"], &["echo"], 1);
    let events = common::play(&mut b, 0, None, Some(1)).unwrap();
    assert_eq!(damaged(&events).len(), 16, "{events:?}");
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::TriggerSkipped { .. }))
            .count(),
        1
    );
    assert_eq!(b.phase(), Phase::PlayerTurn);
}
