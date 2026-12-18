mod common;

use akashic_core::{CardLibrary, LoadError, Row, RulesConfig};

#[test]
fn test_library_loads() {
    let lib = common::library();
    assert_eq!(lib.card("golem").unwrap().cost, 2);
    assert!(matches!(lib.monster("archer").unwrap().row, Row::Back));
}

#[test]
fn duplicate_card_id_is_rejected() {
    let cards = r#"[(id:"a",name:"A",cost:0,kind:Skill(target:None,effects:[])),(id:"a",name:"A",cost:0,kind:Skill(target:None,effects:[]))]"#;
    assert!(
        matches!(CardLibrary::from_ron(cards, "[]"), Err(LoadError::DuplicateId(id)) if id == "a")
    );
}

#[test]
fn monster_without_intents_is_rejected() {
    let monsters = r#"[(id:"m",name:"M",hp:1,row:Front,target_rule:First,intents:[])]"#;
    assert!(
        matches!(CardLibrary::from_ron("[]", monsters), Err(LoadError::EmptyIntents(id)) if id == "m")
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
