mod common;

use akashic_core::{CardLibrary, LoadError, Row, RulesConfig};
use common::sources;

const MONSTER: &str = r#"[(id: "m", name: "M", hp: 1, row: Front, target_rule: First, intents: [Attack(damage: 1)])]"#;

fn card(extra: &str) -> String {
    format!(r#"[(id: "a", name: "A", cost: 0, kind: Creature(attack: 1, hp: 1){extra})]"#)
}

const SPELL: &str = r#"[(id: "a", name: "A", cost: 0, kind: Skill)]"#;

fn load(cards: &str, scripts: &[(&str, &str)]) -> Result<CardLibrary, LoadError> {
    CardLibrary::load(&sources(cards, MONSTER, "", scripts))
}

fn script_error(r: Result<CardLibrary, LoadError>) -> (String, String) {
    match r {
        Err(LoadError::Script { script, message }) => (script, message),
        other => panic!(
            "expected a script error, got {:?}",
            other.map(|_| "a library")
        ),
    }
}

#[test]
fn test_library_loads() {
    let lib = common::library();
    assert_eq!(lib.card("golem").unwrap().cost, 2);
    assert!(matches!(lib.monster("archer").unwrap().row, Row::Back));
}

#[test]
fn loads_the_shipped_data() {
    let lib = CardLibrary::load(&common::data_sources()).expect("shipped data loads");
    assert_eq!(lib.keyword("upkeep").unwrap().param.as_deref(), Some("n"));
    assert!(lib.card("elemental_lord").is_some());
}

#[test]
fn rejects_unknown_keyword() {
    let r = load(&card(r#", keywords: [("flying", None)]"#), &[]);
    assert_eq!(
        r.err(),
        Some(LoadError::UnknownKeyword {
            owner: "a".into(),
            keyword: "flying".into()
        })
    );
}

#[test]
fn rejects_missing_keyword_param() {
    let r = load(&card(r#", keywords: [("upkeep", None)]"#), &[]);
    assert!(matches!(r, Err(LoadError::KeywordParam { .. })));
}

#[test]
fn rejects_unexpected_keyword_param() {
    let r = load(&card(r#", keywords: [("ranged", Some(1))]"#), &[]);
    assert!(matches!(r, Err(LoadError::KeywordParam { .. })));
}

#[test]
fn rejects_keyword_without_script() {
    let r = CardLibrary::load(&sources(
        &card(""),
        MONSTER,
        r#"(id: "x", name: "X", text: "x"),"#,
        &[],
    ));
    assert_eq!(r.err(), Some(LoadError::MissingScript("keywords/x".into())));
}

#[test]
fn rejects_orphan_script() {
    let r = load(&card(""), &[("cards/nope", "return {}")]);
    assert_eq!(r.err(), Some(LoadError::OrphanScript("cards/nope".into())));
}

#[test]
fn rejects_unknown_hook() {
    let (script, message) = script_error(load(
        &card(""),
        &[("cards/a", "return { on_jump = function() end }")],
    ));
    assert_eq!(script, "cards/a");
    assert!(message.contains("on_jump"), "{message}");
}

#[test]
fn rejects_abilities_on_one_shots() {
    script_error(load(SPELL, &[("cards/a", "return { abilities = {} }")]));
}

#[test]
fn rejects_ability_without_text() {
    let r = load(
        &card(""),
        &[(
            "cards/a",
            "return { abilities = { zap = { run = function() end } } }",
        )],
    );
    assert_eq!(
        r.err(),
        Some(LoadError::AbilityText {
            owner: "a".into(),
            ability: "zap".into()
        })
    );
}

#[test]
fn rejects_text_without_ability() {
    let r = load(
        &card(r#", text: (abilities: {"zap": (name: "Zap", text: "Zap it.")})"#),
        &[],
    );
    assert_eq!(
        r.err(),
        Some(LoadError::AbilityText {
            owner: "a".into(),
            ability: "zap".into()
        })
    );
}

#[test]
fn rejects_bad_target() {
    script_error(load(
        SPELL,
        &[(
            "cards/a",
            r#"return { target = "everyone", on_play = function() end }"#,
        )],
    ));
}

#[test]
fn rejects_script_syntax_errors() {
    script_error(load(&card(""), &[("cards/a", "return {")]));
}

#[test]
fn rejects_global_writes_in_scripts() {
    let (_, message) = script_error(load(&card(""), &[("cards/a", "x = 1 return {}")]));
    assert!(message.contains("global"), "{message}");
}

#[test]
fn rejects_monster_without_intents() {
    let monsters = r#"[(id: "m", name: "M", hp: 1, row: Front, target_rule: First)]"#;
    let r = CardLibrary::load(&sources(&card(""), monsters, "", &[]));
    assert_eq!(r.err(), Some(LoadError::EmptyIntents("m".into())));
}

#[test]
fn accepts_monster_with_next_intent_only() {
    let monsters = r#"[(id: "m", name: "M", hp: 1, row: Front, target_rule: First)]"#;
    let scripts = [("monsters/m", "return { next_intent = function() end }")];
    CardLibrary::load(&sources(&card(""), monsters, "", &scripts)).expect("loads");
}

#[test]
fn rejects_duplicate_ids() {
    let cards = format!("[{0}, {0}]", &card("")[1..card("").len() - 1]);
    assert_eq!(
        load(&cards, &[]).err(),
        Some(LoadError::DuplicateId("a".into()))
    );
}

#[test]
fn default_config_matches_spec() {
    let c = RulesConfig::default();
    assert_eq!(
        (
            c.hand_size,
            c.max_energy,
            c.front_cap,
            c.back_cap,
            c.stock_slots
        ),
        (5, 3, 3, 3, 3)
    );
}

#[test]
fn rejects_unknown_card_fields() {
    let r = load(&card(r#", defence: 2"#), &[]);
    let msg = r
        .expect_err("an unknown field must be rejected")
        .to_string();
    assert!(msg.contains("defence"), "{msg}");
}

#[test]
fn rejects_unknown_monster_fields() {
    let bad = r#"[(id: "m", name: "M", hp: 1, row: Front, target_rule: First, intents: [Attack(damage: 1)], defence: 2)]"#;
    let r = CardLibrary::load(&sources(&card(""), bad, "", &[]));
    let msg = r
        .expect_err("an unknown field must be rejected")
        .to_string();
    assert!(msg.contains("defence"), "{msg}");
}
