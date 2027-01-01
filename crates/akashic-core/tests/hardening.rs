//! Regression tests for the final review: hostile or careless scripts at the edges.

mod common;

use std::sync::Arc;

use akashic_core::{Action, Battle, CardLibrary, Event, Outcome, Phase, UnitId};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

const CARDS: &str = r#"
    (id: "errtab", name: "errtab", cost: 0, kind: Phenomenon),
    (id: "boom", name: "boom", cost: 0, kind: Phenomenon),
    (id: "qboom", name: "qboom", cost: 0, kind: Phenomenon),
    (id: "cloak", name: "cloak", cost: 0, kind: Phenomenon),
    (id: "spin", name: "spin", cost: 0, kind: Phenomenon),
    (id: "longkey", name: "longkey", cost: 0, kind: Phenomenon),
    (id: "hoard", name: "hoard", cost: 0, kind: Phenomenon),"#;
const MONSTERS: &str = r#"
    (id: "hogmob", name: "hogmob", hp: 20, row: Front, keywords: [("hogkw", None)], target_rule: First, intents: [Attack(damage: 1)]),
    (id: "qhog", name: "qhog", hp: 20, row: Front, keywords: [("qhogkw", None)], target_rule: First, intents: [Attack(damage: 1)]),
    (id: "slowmob", name: "slowmob", hp: 20, row: Front, keywords: [("slow", None)], target_rule: First, intents: [Attack(damage: 1)]),
    (id: "loopmob", name: "loopmob", hp: 20, row: Front, keywords: [("loopy", None)], target_rule: First, intents: [Attack(damage: 1)]),
    (id: "hexer", name: "hexer", hp: 20, row: Back, target_rule: First, intents: [],
        text: (abilities: {"hex": (name: "Hex", text: "Deal 3.")})),"#;
const KEYWORDS: &str = r#"(id: "hogkw", name: "Hog", text: "x."), (id: "qhogkw", name: "QHog", text: "x."),
    (id: "slow", name: "Slow", text: "x."), (id: "shroud", name: "Shroud", text: "x."), (id: "loopy", name: "Loopy", text: "x."),"#;

fn library(spin: usize) -> Arc<CardLibrary> {
    let spin = format!(
        "return {{ on_play = function(ctx, self) for i = 1, {spin} do end ctx:gain_energy(1) end }}"
    );
    let scripts: Vec<(&str, &str)> = vec![
        (
            "cards/errtab",
            "return { on_play = function(ctx, self) error({}) end }",
        ),
        (
            "cards/boom",
            r#"return { target = "enemy_unit", on_play = function(ctx, self, t) ctx:damage(t, 1) error("after") end }"#,
        ),
        (
            "cards/qboom",
            r#"return { target = "enemy_unit", on_play = function(ctx, self, t) local a = ctx:attack(t) error("after") end }"#,
        ),
        (
            "cards/cloak",
            r#"return { on_play = function(ctx, self) ctx:add_status(ctx:player(), "shroud") end }"#,
        ),
        ("cards/spin", Box::leak(spin.into_boxed_str())),
        (
            "cards/longkey",
            r#"return { on_play = function(ctx, self) ctx:set(self, ("k"):rep(65), 1) end }"#,
        ),
        (
            "cards/hoard",
            r#"return { on_play = function(ctx, self) for i = 1, 65 do ctx:set(self, "k" .. i, 1) end end }"#,
        ),
        (
            "keywords/hogkw",
            r#"return { on_damaged = function(ctx, self) local s = ("x"):rep(40 * 1024 * 1024) end }"#,
        ),
        (
            "keywords/qhogkw",
            r#"return { attack = function(ctx, self, n, v) local s = ("x"):rep(40 * 1024 * 1024) end }"#,
        ),
        (
            "keywords/slow",
            "return { attack = function(ctx, self, n, v) for i = 1, 517 do end end }",
        ),
        (
            "keywords/shroud",
            "return { can_be_targeted = function(ctx, self, n, source, card, v) return false end }",
        ),
        (
            "keywords/loopy",
            "return { attack = function(ctx, self, n, v) return ctx:attack(self) end }",
        ),
        (
            "monsters/hexer",
            r#"return {
            abilities = { hex = { target = "enemy_unit", run = function(ctx, self, t) ctx:damage(t, 3) end } },
            next_intent = function(ctx, self) return { ability = "hex", target = ctx:player() } end }"#,
        ),
    ];
    let sources = common::sources(
        &with(common::CARDS, CARDS),
        &with(common::MONSTERS, MONSTERS),
        KEYWORDS,
        &scripts,
    );
    Arc::new(CardLibrary::load(&sources).expect("loads"))
}

fn battle(library: &Arc<CardLibrary>, deck: &[&str], enemies: &[&str]) -> Battle {
    // Pad the deck to hand_size: the setup refuses a deck shorter than the opening hand.
    let mut deck = deck.to_vec();
    while deck.len() < akashic_core::RulesConfig::default().hand_size {
        deck.push("spark");
    }
    Battle::new(library.clone(), common::setup(&deck, enemies)).unwrap()
}

fn has_script_error(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::ScriptError { .. }))
}

#[test]
fn recursive_rule_query_is_cut_off_with_a_diagnostic() {
    // A small stack, as on test threads and task pools: deep recursion must not overflow it.
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let library = library(1);
            let b = battle(&library, &[], &["loopmob"]);
            let _ = b.attack(UnitId(1));
            library.diagnostics()
        })
        .unwrap();
    let diagnostics = handle.join().expect("no stack overflow");
    assert!(
        diagnostics.iter().any(|d| d.contains("nested too deeply")),
        "{diagnostics:?}"
    );
}

#[test]
fn fault_survives_an_enclosing_hook_error() {
    let library = library(1);
    for (card, monster) in [("boom", "hogmob"), ("qboom", "qhog")] {
        let mut b = battle(&library, &[card], &[monster]);
        let events = common::play(&mut b, 0, None, Some(1)).unwrap();
        assert_eq!(
            b.phase(),
            Phase::Finished(Outcome::Fault),
            "{card}: {events:?}"
        );
        assert!(b.fault().is_some(), "{card}");
        assert_eq!(
            events.last(),
            Some(&Event::BattleEnded(Outcome::Fault)),
            "{card}: {events:?}"
        );
    }
}

#[test]
fn instruction_budget_does_not_depend_on_earlier_calls() {
    for spin in (98_500..=100_200).step_by(37) {
        let library = library(spin);
        let outcomes: Vec<bool> = (0..4)
            .map(|queries| {
                let mut b = battle(&library, &["spin"], &["slowmob"]);
                for _ in 0..queries {
                    let _ = b.attack(UnitId(1));
                }
                has_script_error(&common::play(&mut b, 0, None, None).unwrap())
            })
            .collect();
        assert!(
            outcomes.iter().all(|o| *o == outcomes[0]),
            "spin {spin}: {outcomes:?}"
        );
    }
}

#[test]
fn memory_keys_and_entries_are_capped() {
    let library = library(1);
    for card in ["longkey", "hoard"] {
        let mut b = battle(&library, &[card], &["goblin"]);
        let events = common::play(&mut b, 0, None, None).unwrap();
        assert!(has_script_error(&events), "{card}: {events:?}");
    }
}

#[test]
fn monster_abilities_respect_can_be_targeted() {
    let library = library(1);
    let mut b = battle(&library, &["cloak"; 6], &["hexer"]);
    common::play(&mut b, 0, None, None).unwrap();
    b.apply(Action::DeclareAttacks(vec![])).unwrap(); // the hex chosen at the start is skipped
    let hp = b.unit(b.player_id()).unwrap().hp;
    assert_eq!(hp, 30);
    assert_eq!(
        b.intent(UnitId(1)),
        None,
        "a shrouded player cannot be chosen"
    );
    b.apply(Action::DeclareAttacks(vec![])).unwrap();
    assert_eq!(b.unit(b.player_id()).unwrap().hp, hp);
}

#[test]
fn error_values_never_show_addresses() {
    let library = library(1);
    let mut b = battle(&library, &["errtab"], &["goblin"]);
    let events = common::play(&mut b, 0, None, None).unwrap();
    let message = events
        .iter()
        .find_map(|e| {
            if let Event::ScriptError { message, .. } = e {
                Some(message.clone())
            } else {
                None
            }
        })
        .unwrap();
    assert!(!message.contains("0x"), "{message}");
    assert!(message.contains("<table>"), "{message}");
}
