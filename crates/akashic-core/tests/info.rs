//! What the AI sees (scripts, never human text) and what a human sees (text, never scripts).

mod common;

use std::sync::Arc;

use akashic_core::{
    Action, Battle, CardLibrary, Event, Row, UnitId, card_info, human_card_text,
    keyword_hover_text, keyword_info, render_human, render_text,
};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

const CARDS: &str = r#"
    (id: "secret_bolt", name: "Secret Bolt", cost: 0, kind: Phenomenon, flavor: Some("SECRET-FLAVOR"),
        text: (effect: Some("SECRET-EFFECT"))),
    (id: "secret_archer", name: "Secret Archer", cost: 0, kind: Creature(attack: 1, hp: 4),
        keywords: [("ranged", None), ("upkeep", Some(1))],
        text: (abilities: {"aim": (name: "Aim", text: "SECRET-ABILITY")})),
    (id: "secret_charm", name: "Secret Charm", cost: 0, kind: Equipment(attack: 1), keywords: [("secret_kw", None)]),
    (id: "self_hex", name: "Self Hex", cost: 0, kind: Phenomenon, text: (effect: Some("Weaken an ally."))),"#;

const SCRIPTS: [(&str, &str); 6] = [
    (
        "cards/secret_bolt",
        "-- SECRET-COMMENT\nreturn { target = \"enemy_unit\", on_play = function(ctx, self, target)\n  ctx:damage(target, 3) -- SECRET-COMMENT\nend }",
    ),
    (
        "cards/secret_archer",
        r#"return { abilities = { aim = { target = "enemy_unit",
        run = function(ctx, self, target) ctx:damage(target, 1) end } } }"#,
    ),
    (
        "cards/secret_charm",
        r#"return { on_enter = function(ctx, self) ctx:add_token(self, "attack", 1) end }"#,
    ),
    (
        "cards/self_hex",
        r#"return { target = "ally_unit", on_play = function(ctx, self, target)
        ctx:add_status(target, "weak", nil, { turns = 1 }) end }"#,
    ),
    ("keywords/secret_kw", "return {}"),
    ("keywords/weak", "return {}"),
];

fn library() -> Arc<CardLibrary> {
    let keywords = r#"(id: "secret_kw", name: "Secret", text: "SECRET-KEYWORD"), (id: "weak", name: "Weak", text: "Weak."),"#;
    Arc::new(
        CardLibrary::load(&common::sources(
            &with(common::CARDS, CARDS),
            common::MONSTERS,
            keywords,
            &SCRIPTS,
        ))
        .unwrap(),
    )
}

fn battle(deck: &[&str]) -> Battle {
    Battle::new(library(), common::setup(deck, &["slime"])).expect("valid setup")
}

fn summon(b: &mut Battle, card: u32) -> UnitId {
    let events = common::play(b, card, Some(Row::Front), None).unwrap();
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

/// A board with the archer summoned and wearing the charm, and the bolt still in hand.
fn full_board() -> (Battle, UnitId) {
    let mut b = battle(&common::pad(&[
        "secret_bolt",
        "secret_archer",
        "secret_charm",
    ]));
    let archer = summon(&mut b, 1);
    common::play(&mut b, 2, None, Some(archer.0)).unwrap();
    (b, archer)
}

const SECRETS: [&str; 5] = [
    "SECRET-EFFECT",
    "SECRET-ABILITY",
    "SECRET-KEYWORD",
    "SECRET-FLAVOR",
    "SECRET-COMMENT",
];

#[test]
fn ai_board_shows_hand_scripts_without_comments() {
    let b = battle(&common::pad(&["secret_bolt"]));
    let t = render_text(&b);
    assert!(
        t.contains("  [C0] Secret Bolt (cost 0) phenomenon, target enemy unit\n    script:\n"),
        "{t}"
    );
    assert!(t.contains("      ctx:damage(target, 3)"), "{t}");
    assert!(!t.contains("SECRET-COMMENT"), "{t}");
}

#[test]
fn ai_never_sees_human_text() {
    let (b, archer) = full_board();
    let mut views = vec![
        render_text(&b),
        keyword_info(b.library(), "secret_kw").unwrap(),
    ];
    for x in [
        format!("U{}", archer.0),
        "C0".into(),
        "secret_bolt".into(),
        "secret_archer".into(),
        "secret_charm".into(),
    ] {
        views.push(card_info(&b, &x).unwrap_or_else(|e| panic!("{x}: {e}")));
    }
    for view in views {
        for secret in SECRETS {
            assert!(!view.contains(secret), "{secret} in\n{view}");
        }
    }
}

#[test]
fn human_board_shows_text_not_scripts() {
    let (b, _) = full_board();
    let t = render_human(&b);
    assert!(
        t.contains("  [C0] Secret Bolt (cost 0) phenomenon, target enemy unit: SECRET-EFFECT"),
        "{t}"
    );
    assert!(!t.contains("ctx:"), "{t}");
    assert_eq!(
        human_card_text(b.library(), "secret_archer"),
        "Ranged. Upkeep 1. Aim: SECRET-ABILITY"
    );
    assert_eq!(human_card_text(b.library(), "secret_bolt"), "SECRET-EFFECT");
    assert_eq!(
        keyword_hover_text(b.library(), "secret_kw", None).as_deref(),
        Some("SECRET-KEYWORD")
    );
    let upkeep = keyword_hover_text(b.library(), "upkeep", Some(2)).unwrap();
    assert!(upkeep.contains('2') && !upkeep.contains("{n}"), "{upkeep}");
}

#[test]
fn unit_line_shows_keywords_statuses_and_tapped() {
    let mut b = battle(&common::pad(&["secret_archer", "secret_charm", "self_hex"]));
    let archer = summon(&mut b, 0);
    common::play(&mut b, 1, None, Some(archer.0)).unwrap();
    common::play(&mut b, 2, None, Some(archer.0)).unwrap();
    b.debug_clear_summoning_sickness();
    b.apply(Action::Activate {
        unit: archer,
        source: None,
        ability: "aim".into(),
        target: Some(UnitId(1)),
    })
    .unwrap();
    let t = render_text(&b);
    let line = t
        .lines()
        .find(|l| l.contains(&format!("[U{}]", archer.0)))
        .unwrap();
    assert_eq!(
        line,
        format!(
            "  [U{}] Secret Archer HP 4/4 ATK 3 Ranged Upkeep 1 Secret (tapped) | statuses: Weak (1 turns) | equipment: Secret Charm",
            archer.0
        )
    );
}

#[test]
fn card_info_for_unit_includes_equipment_scripts() {
    let (b, archer) = full_board();
    let info = card_info(&b, &format!("U{}", archer.0)).unwrap();
    assert!(
        info.starts_with(&format!(
            "Unit U{}: Secret Archer, front row, HP 4/4, ATK 3\n",
            archer.0
        )),
        "{info}"
    );
    for s in [
        "Card: Secret Archer (secret_archer)",
        "Keywords: Ranged, Upkeep 1",
        r#"Abilities: aim "Aim" (target enemy unit, cost: tap)"#,
        "Equipment: Secret Charm",
        "Card: Secret Charm (secret_charm)",
        r#"ctx:add_token(self, "attack", 1)"#,
    ] {
        assert!(info.contains(s), "missing {s:?} in\n{info}");
    }
    let monster = card_info(&b, "U1").unwrap();
    assert!(
        monster.contains("Monster: slime (slime)") && monster.contains("Intents: attack 6"),
        "{monster}"
    );
    assert!(
        card_info(&b, "C0")
            .unwrap()
            .starts_with("Card: Secret Bolt (secret_bolt)")
    );
}

#[test]
fn card_info_rejects_unknown() {
    let b = battle(&common::pad(&["secret_bolt"]));
    assert_eq!(
        card_info(&b, "nope"),
        Err("no unit, card or card id 'nope'".to_string())
    );
    assert!(card_info(&b, "U99").is_err());
    assert!(card_info(&b, "S0").is_err());
}

#[test]
fn keyword_info_shows_param_and_script() {
    let b = battle(&common::pad(&[]));
    let info = keyword_info(b.library(), "upkeep").unwrap();
    assert!(
        info.starts_with("Keyword: Upkeep (upkeep)\nParameter: n\nScript:\n"),
        "{info}"
    );
    assert!(info.contains("value + n"), "{info}");
    assert!(
        keyword_info(b.library(), "ranged")
            .unwrap()
            .contains("Parameter: none")
    );
    assert!(keyword_info(b.library(), "nope").is_err());
}
