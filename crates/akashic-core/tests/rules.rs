//! Rule queries folded through a unit's layers: own script and keywords, equipment, temporaries.

mod common;

use std::sync::Arc;

use akashic_core::{Action, ActionError, Battle, CardLibrary, Row, UnitId};

const RANGED: &str = "return {
  can_attack = function(ctx, self, n, value) return value or ctx:is_ready(self) end,
  can_reach = function(ctx, self, n, target, value) return true end,
}";

fn keyword(id: &str) -> String {
    format!(r#"(id: "{id}", name: "{id}", text: "{id}"),"#)
}

fn param_keyword(id: &str) -> String {
    format!(r#"(id: "{id}", name: "{id}", param: Some("n"), text: "{id} {{n}}"),"#)
}

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

fn library(
    cards: &str,
    monsters: &str,
    keywords: &str,
    scripts: &[(&str, &str)],
) -> Arc<CardLibrary> {
    let sources = common::sources(
        &with(common::CARDS, cards),
        &with(common::MONSTERS, monsters),
        keywords,
        scripts,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(lib: &Arc<CardLibrary>, deck: &[&str], enemies: &[&str]) -> Battle {
    let mut setup = common::setup(&common::pad(deck), enemies);
    setup.config.hand_size = setup.deck.len();
    Battle::new(lib.clone(), setup).expect("valid setup")
}

/// Plays a cost-0 creature (hand card `card`) into `row`, then equips hand card `equip` on it.
fn creature_with(b: &mut Battle, card: u32, row: Row, equip: Option<u32>) -> UnitId {
    let events = common::play(b, card, Some(row), None).unwrap();
    let unit = events
        .iter()
        .find_map(|e| {
            if let akashic_core::Event::Summoned { unit, .. } = e {
                Some(*unit)
            } else {
                None
            }
        })
        .unwrap();
    if let Some(e) = equip {
        common::play(b, e, None, Some(unit.0)).unwrap();
    }
    b.debug_clear_summoning_sickness();
    unit
}

#[test]
fn mod_keyword_can_grant_back_row_attacks() {
    let lib = library(
        r#"(id: "sn", name: "Sn", cost: 0, kind: Creature(attack: 1, hp: 1), keywords: [("sniper", None)]),"#,
        "",
        &keyword("sniper"),
        &[("keywords/sniper", RANGED)],
    );
    let mut b = battle(&lib, &["sn"], &["goblin", "archer"]);
    let u = creature_with(&mut b, 0, Row::Back, None);
    assert!(b.can_attack(u));
    assert!(
        b.attackable_targets(u).contains(&UnitId(2)),
        "reaches the archer in the back row"
    );
}

#[test]
fn equipment_overrides_innate_keyword() {
    let scripts = [
        (
            "keywords/pacifist",
            "return { can_attack = function(ctx, self, n, value) return false end }",
        ),
        (
            "keywords/brave",
            "return { can_attack = function(ctx, self, n, value) return ctx:is_ready(self) end }",
        ),
    ];
    let keywords = keyword("pacifist") + &keyword("brave");
    let cards = r#"
        (id: "calm", name: "Calm", cost: 0, kind: Creature(attack: 1, hp: 3), keywords: [("pacifist", None)]),
        (id: "bold", name: "Bold", cost: 0, kind: Creature(attack: 1, hp: 3), keywords: [("brave", None)]),
        (id: "banner", name: "Banner", cost: 0, kind: Equipment(), keywords: [("brave", None)]),
        (id: "chain", name: "Chain", cost: 0, kind: Equipment(), keywords: [("pacifist", None)]),"#;
    let lib = library(cards, "", &keywords, &scripts);

    let mut b = battle(&lib, &["calm", "banner"], &["goblin"]);
    let u = creature_with(&mut b, 0, Row::Front, Some(1));
    assert!(
        b.can_attack(u),
        "the brave banner overrides innate pacifism"
    );

    let mut b = battle(&lib, &["bold", "chain"], &["goblin"]);
    let u = creature_with(&mut b, 0, Row::Front, Some(1));
    assert!(!b.can_attack(u), "the chain overrides innate bravery");
}

#[test]
fn duplicate_keyword_later_layer_wins() {
    let cards = r#"
        (id: "knight", name: "Knight", cost: 0, kind: Creature(attack: 1, hp: 3), keywords: [("armor", Some(1))]),
        (id: "plate", name: "Plate", cost: 0, kind: Equipment(), keywords: [("armor", Some(3))]),"#;
    let script = "return { defense = function(ctx, self, n, value) return value + n end }";
    let lib = library(
        cards,
        "",
        &param_keyword("armor"),
        &[("keywords/armor", script)],
    );
    let mut b = battle(&lib, &["knight", "plate"], &["goblin"]);
    let u = creature_with(&mut b, 0, Row::Front, Some(1));
    assert_eq!(b.defense(u), 3);
    assert_eq!(b.keywords(u).len(), 1);
}

#[test]
fn stat_layers_keep_equipment_and_tokens() {
    let cards = r#"
        (id: "brute", name: "Brute", cost: 0, kind: Creature(attack: 1, hp: 3)),
        (id: "club", name: "Club", cost: 0, kind: Equipment(attack: 1)),
        (id: "rage", name: "Rage", cost: 0, kind: Alteration),"#;
    let script = "return { attack = function(ctx, self, value) return 5 end }";
    let rage = r#"return { target = "ally_unit", on_play = function(ctx, self, target) ctx:add_token(target, "attack", 2) end }"#;
    let lib = library(
        cards,
        "",
        "",
        &[("cards/brute", script), ("cards/rage", rage)],
    );
    let mut b = battle(&lib, &["brute", "club", "rage"], &["goblin"]);
    let u = creature_with(&mut b, 0, Row::Front, Some(1));
    common::play(&mut b, 2, None, Some(u.0)).unwrap();
    assert_eq!(b.attack(u), 8);
}

#[test]
fn float_from_query_keeps_value() {
    let cards = r#"(id: "odd", name: "Odd", cost: 0, kind: Creature(attack: 2, hp: 3), keywords: [("floaty", None)]),"#;
    let script = "return { attack = function(ctx, self, n, value) return 1.5 end }";
    let lib = library(
        cards,
        "",
        &keyword("floaty"),
        &[("keywords/floaty", script)],
    );
    let mut b = battle(&lib, &["odd"], &["goblin"]);
    let u = creature_with(&mut b, 0, Row::Front, None);
    assert_eq!(b.attack(u), 2);
    assert!(
        lib.diagnostics().iter().any(|d| d.contains("float")),
        "{:?}",
        lib.diagnostics()
    );
}

#[test]
fn can_be_targeted_blocks_cards_and_attacks() {
    let monsters = r#"(id: "ghost", name: "ghost", hp: 3, row: Front, keywords: [("untouchable", None)],
        target_rule: First, intents: [Attack(damage: 1)]),"#;
    let script =
        "return { can_be_targeted = function(ctx, self, n, source, card, value) return false end }";
    let lib = library(
        "",
        monsters,
        &keyword("untouchable"),
        &[("keywords/untouchable", script)],
    );
    let mut b = battle(&lib, &["spark"], &["ghost"]);
    let ghost = UnitId(1);
    assert!(
        !b.legal_actions()
            .iter()
            .any(|a| matches!(a, Action::PlayCard { target: Some(t), .. } if *t == ghost))
    );
    assert_eq!(
        common::play(&mut b, 0, None, Some(1)),
        Err(ActionError::InvalidTarget)
    );
    assert!(!b.attackable_targets(b.player_id()).contains(&ghost));
}

#[test]
fn upkeep_comes_from_the_keyword_script() {
    let cards = r#"(id: "tyrant", name: "Tyrant", cost: 0, kind: Creature(attack: 1, hp: 9), keywords: [("upkeep", Some(2))]),"#;
    let lib = library(cards, "", "", &[]);
    let mut b = battle(&lib, &["tyrant"], &["goblin"]);
    creature_with(&mut b, 0, Row::Back, None);
    b.apply(Action::DeclareAttacks(vec![])).unwrap();
    assert_eq!(b.energy(), 1);
}
