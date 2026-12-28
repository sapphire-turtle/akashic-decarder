//! Monsters: intents chosen by Lua, ability intents, keywords on telegraphs, and faults.

mod common;

use std::sync::Arc;

use akashic_core::{
    Action, Battle, CardLibrary, Event, Intent, Outcome, Phase, Row, UnitId, render_text,
};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

const CARDS: &str = r#"
    (id: "frail", name: "Frail", cost: 0, kind: Creature(attack: 1, hp: 2), keywords: [("fragile", None)]),
    (id: "hog", name: "Hog", cost: 0, kind: Phenomenon),"#;

const MONSTERS: &str = r#"
    (id: "counter_mob", name: "counter_mob", hp: 20, row: Front, target_rule: PreferPlayer, intents: []),
    (id: "dice_mob", name: "dice_mob", hp: 20, row: Front, target_rule: PreferPlayer, intents: []),
    (id: "shaman", name: "shaman", hp: 20, row: Back, target_rule: First, intents: [],
        text: (abilities: {"hex": (name: "Hex", text: "Deal 3 damage to an enemy unit.")})),
    (id: "strongman", name: "strongman", hp: 20, row: Front, keywords: [("strength", Some(2))], target_rule: PreferPlayer,
        intents: [Attack(damage: 6)]),
    (id: "broken_mob", name: "broken_mob", hp: 20, row: Front, target_rule: First, intents: []),"#;

const SCRIPTS: [(&str, &str); 8] = [
    ("cards/frail", "return {}"),
    (
        "cards/hog",
        r#"return { on_play = function(ctx, self) local s = string.rep("x", 40 * 1024 * 1024) end }"#,
    ),
    (
        "monsters/counter_mob",
        "return { next_intent = function(ctx, self) return { attack = ctx:turn() + 1 } end }",
    ),
    (
        "monsters/dice_mob",
        "return { next_intent = function(ctx, self) return { attack = ctx:random(3) } end }",
    ),
    // Hexes the last enemy unit: the player at first, a creature once there is one.
    (
        "monsters/shaman",
        r#"return {
        abilities = { hex = { target = "enemy_unit", run = function(ctx, self, target) ctx:damage(target, 3) end } },
        next_intent = function(ctx, self)
            local enemies = ctx:enemies(self)
            return { ability = "hex", target = enemies[#enemies] }
        end }"#,
    ),
    (
        "monsters/broken_mob",
        "return { next_intent = function(ctx, self) return { attack = 1.5 } end }",
    ),
    (
        "keywords/strength",
        "return { damage_dealt = function(ctx, self, n, target, value) return value + n end }",
    ),
    (
        "keywords/fragile",
        "return { on_turn_start = function(ctx, self) ctx:damage(self, 99) end }",
    ),
];

fn library() -> Arc<CardLibrary> {
    let keywords = r#"(id: "strength", name: "Strength", param: Some("n"), text: "Deals {n} more damage."),
        (id: "fragile", name: "Fragile", text: "Dies at the start of your turn."),"#;
    let sources = common::sources(
        &with(common::CARDS, CARDS),
        &with(common::MONSTERS, MONSTERS),
        keywords,
        &SCRIPTS,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(deck: &[&str], enemies: &[&str]) -> Battle {
    Battle::new(library(), common::setup(deck, enemies)).expect("valid setup")
}

fn end_turn(b: &mut Battle) -> Vec<Event> {
    b.apply(Action::DeclareAttacks(vec![])).unwrap()
}

fn player_hp(b: &Battle) -> u32 {
    b.unit(b.player_id()).unwrap().hp
}

#[test]
fn next_intent_replaces_the_list() {
    let mut b = battle(&common::pad(&[]), &["counter_mob"]);
    assert_eq!(b.intent(UnitId(1)), Some(&Intent::Attack { damage: 2 }));
    end_turn(&mut b);
    assert_eq!(b.intent(UnitId(1)), Some(&Intent::Attack { damage: 3 }));
}

#[test]
fn next_intent_random_is_deterministic() {
    let intents = || {
        let mut b = battle(&common::pad(&[]), &["dice_mob"]);
        let mut seen = vec![b.intent(UnitId(1)).cloned()];
        for _ in 0..4 {
            end_turn(&mut b);
            seen.push(b.intent(UnitId(1)).cloned());
        }
        seen
    };
    let first = intents();
    assert!(
        first
            .iter()
            .all(|i| matches!(i, Some(Intent::Attack { damage: 1..=3 }))),
        "{first:?}"
    );
    assert_eq!(first, intents());
}

#[test]
fn monster_ability_intent_runs() {
    let mut b = battle(&common::pad(&[]), &["shaman"]);
    assert_eq!(
        b.intent(UnitId(1)),
        Some(&Intent::Ability {
            ability: "hex".into(),
            target: Some(b.player_id())
        })
    );
    let lost = 3u32.saturating_sub(b.defense(b.player_id()));
    end_turn(&mut b);
    assert_eq!(player_hp(&b), 30 - lost);
}

#[test]
fn ability_intent_shows_its_name() {
    let b = battle(&common::pad(&[]), &["shaman"]);
    assert!(
        render_text(&b).contains("intent: Hex"),
        "{}",
        render_text(&b)
    );
}

#[test]
fn dead_ability_target_is_skipped() {
    let mut b = battle(&common::pad(&["frail"]), &["shaman"]);
    let frail = common::play(&mut b, 0, Some(Row::Front), None).unwrap();
    let frail = frail
        .iter()
        .find_map(|e| {
            if let Event::Summoned { unit, .. } = e {
                Some(*unit)
            } else {
                None
            }
        })
        .unwrap();
    end_turn(&mut b); // hexes the player, then picks the creature
    assert_eq!(
        b.intent(UnitId(1)),
        Some(&Intent::Ability {
            ability: "hex".into(),
            target: Some(frail)
        })
    );
    assert!(
        b.unit(frail).is_none(),
        "fragile dies at the start of the turn"
    );
    let hp = player_hp(&b);
    let events = end_turn(&mut b);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::ScriptError { .. } | Event::Damaged { .. })),
        "{events:?}"
    );
    assert_eq!(player_hp(&b), hp);
}

#[test]
fn strength_shows_in_the_telegraph() {
    let mut b = battle(&common::pad(&[]), &["strongman"]);
    assert_eq!(b.intent_damage(UnitId(1)), Some(8));
    let lost = 8u32.saturating_sub(b.defense(b.player_id()));
    end_turn(&mut b);
    assert_eq!(player_hp(&b), 30 - lost);
}

#[test]
fn invalid_intent_is_a_script_error() {
    let mut b = battle(&common::pad(&[]), &["broken_mob"]);
    assert_eq!(b.intent(UnitId(1)), None);
    let events = end_turn(&mut b);
    assert!(events.iter().any(|e| matches!(e, Event::ScriptError { hook, .. } if hook == "monsters/broken_mob.next_intent")), "{events:?}");
    assert!(
        !events.iter().any(|e| matches!(e, Event::Attacked { .. })),
        "{events:?}"
    );
    assert_eq!(player_hp(&b), 30);
    assert_eq!(b.intent(UnitId(1)), None);
}

#[test]
fn memory_fault_ends_the_battle() {
    let mut b = battle(&common::pad(&["hog"]), &["goblin"]);
    let events = common::play(&mut b, 0, None, None).unwrap();
    assert!(
        events.contains(&Event::BattleEnded(Outcome::Fault)),
        "{events:?}"
    );
    assert_eq!(b.phase(), Phase::Finished(Outcome::Fault));
    assert!(b.fault().is_some_and(|m| !m.is_empty()));
    assert!(b.legal_actions().is_empty());
}
