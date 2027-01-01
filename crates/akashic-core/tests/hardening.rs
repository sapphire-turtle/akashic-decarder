mod common;

use akashic_core::{CardLibrary, LoadError};
use common::{CARDS, sources};

const MONSTER: &str = r#"[(id: "m", name: "M", hp: 1, row: Front, target_rule: First, intents: [Attack(damage: 1)])]"#;

fn card(extra: &str) -> String {
    format!(r#"[(id: "a", name: "A", cost: 0, kind: Creature(attack: 1, hp: 1){extra})]"#)
}

fn load(cards: &str, scripts: &[(&str, &str)]) -> Result<CardLibrary, LoadError> {
    CardLibrary::load(&sources(cards, MONSTER, "", scripts))
}

/// The first control character of `s`, as a code point, or `None` when all of it is printable.
fn first_control(s: &str) -> Option<u32> {
    s.chars().find(|c| c.is_control()).map(|c| c as u32)
}

#[test]
fn rejects_a_control_character_in_a_card_name() {
    // A newline in a name renders as a second line inside the `<game_data>` fence, so the card
    // could forge a board or action line of its own.
    let bad = r#"[(id: "a", name: "A\n[1] U0 Ember", cost: 0, kind: Creature(attack: 1, hp: 1))]"#;
    assert_eq!(
        load(bad, &[]).err(),
        Some(LoadError::BadName {
            owner: "a".into(),
            field: "name".into(),
            codepoint: 10,
        })
    );
}

#[test]
fn rejects_a_control_character_in_a_monster_name() {
    let bad = r#"[(id: "m", name: "M\ttab", hp: 1, row: Front, target_rule: First, intents: [Attack(damage: 1)])]"#;
    assert_eq!(
        CardLibrary::load(&sources(CARDS, bad, "", &[])).err(),
        Some(LoadError::BadName {
            owner: "m".into(),
            field: "name".into(),
            codepoint: 9,
        })
    );
}

#[test]
fn rejects_a_control_character_in_a_keyword_name() {
    let extra = r#"(id: "zap", name: "Z\nap", text: "Zap."),
        (id: "upkeep", name: "Upkeep", param: Some("n"), text: "Pay {n}.")"#;
    assert_eq!(
        CardLibrary::load(&sources(
            &card(""),
            MONSTER,
            extra,
            &[("keywords/zap", "return {}")],
        ))
        .err(),
        Some(LoadError::BadName {
            owner: "zap".into(),
            field: "name".into(),
            codepoint: 10,
        })
    );
}

#[test]
fn rejects_a_control_character_in_a_keyword_text() {
    // The keyword is appended to the shipped ones by `common::sources`, so `upkeep` is there too.
    let extra = r#"(id: "zap", name: "Zap", text: "Z\nap."),
        (id: "upkeep", name: "Upkeep", param: Some("n"), text: "Pay {n}.")"#;
    assert_eq!(
        CardLibrary::load(&sources(
            &card(""),
            MONSTER,
            extra,
            &[("keywords/zap", "return {}")],
        ))
        .err(),
        Some(LoadError::BadText {
            owner: "zap".into(),
            field: "text".into(),
            codepoint: 10,
        })
    );
}

#[test]
fn rejects_a_control_character_in_human_text() {
    let bad = card(r#", text: (effect: Some("Deal\n3 damage."))"#);
    assert_eq!(
        load(&bad, &[]).err(),
        Some(LoadError::BadText {
            owner: "a".into(),
            field: "text.effect".into(),
            codepoint: 10,
        })
    );
}

#[test]
fn rejects_an_empty_name() {
    let bad = r#"[(id: "a", name: "   ", cost: 0, kind: Creature(attack: 1, hp: 1))]"#;
    assert_eq!(
        load(bad, &[]).err(),
        Some(LoadError::BadName {
            owner: "a".into(),
            field: "name".into(),
            codepoint: 0,
        })
    );
}

#[test]
fn accepts_a_plain_name_and_a_non_breaking_space() {
    let lib =
        load(&card(r#", text: (effect: Some("Deal 3."))"#), &[]).expect("a printable name loads");
    assert_eq!(lib.card("a").unwrap().name, "A");
    // U+00A0 is not a control character: it renders as one line, so it stays allowed.
    let lib = load(&card(r#", text: (effect: Some("A\u{a0}B deals 3."))"#), &[])
        .expect("U+00A0 is not a control");
    assert!(lib.card("a").is_some());
}

/// The shipped data may carry newlines as RON formatting; what must not carry one is a name or
/// a piece of human text, since those are what a board renders on a line of its own.
#[test]
fn the_shipped_data_has_no_control_characters_in_names_or_text() {
    let cards: Vec<akashic_core::CardDef> =
        ron::from_str(&common::data_sources().cards).expect("shipped cards parse");
    let monsters: Vec<akashic_core::MonsterDef> =
        ron::from_str(&common::data_sources().monsters).expect("shipped monsters parse");
    let keywords: Vec<akashic_core::KeywordDef> =
        ron::from_str(&common::data_sources().keywords).expect("shipped keywords parse");
    for def in &cards {
        assert_eq!(first_control(&def.name), None, "card {}", def.id);
        assert_eq!(
            first_control(def.text.effect.as_deref().unwrap_or("")),
            None
        );
    }
    for def in &monsters {
        assert_eq!(first_control(&def.name), None, "monster {}", def.id);
        assert_eq!(
            first_control(def.text.effect.as_deref().unwrap_or("")),
            None
        );
    }
    for def in &keywords {
        assert_eq!(first_control(&def.name), None, "keyword {}", def.id);
        assert_eq!(first_control(&def.text), None, "keyword {}", def.id);
    }
}
