#![allow(dead_code)]

use std::sync::Arc;

use akashic_core::CardLibrary;

pub const CARDS: &str = r#"[
    (id: "spark", name: "Spark", cost: 1, kind: Phenomenon(target: EnemyUnit, effects: [Damage(3)])),
    (id: "blizzard", name: "Blizzard", cost: 2, kind: Phenomenon(target: AllEnemies, effects: [Damage(2)])),
    (id: "squire", name: "Squire", cost: 1, kind: Creature(attack: 1, hp: 2)),
    (id: "golem", name: "Golem", cost: 2, kind: Creature(attack: 3, hp: 5)),
    (id: "thorn", name: "Thorn", cost: 1, kind: Creature(attack: 2, hp: 3, keywords: [Counter])),
    (id: "lord", name: "Lord", cost: 2, kind: Creature(attack: 6, hp: 8, upkeep: 1)),
    (id: "bow", name: "Bow", cost: 1, kind: Equipment(attack: 1, keywords: [Ranged])),
    (id: "shield", name: "Shield", cost: 1, kind: Equipment(defense: 2)),
    (id: "potion", name: "Potion", cost: 1, kind: Consumable(target: None, effects: [HealPlayer(5)])),
    (id: "guard_up", name: "Guard Up", cost: 1, kind: Alteration(target: AllyUnit, effects: [AddToken(Defense(2))])),
    (id: "meditate", name: "Meditate", cost: 0, kind: Skill(target: None, effects: [GainEnergy(1), Draw(1)])),
    (id: "drain", name: "Drain", cost: 1, kind: Skill(target: EnemyUnit, effects: [Damage(2), HealPlayer(2)])),
    (id: "vest", name: "Vest", cost: 1, kind: Equipment(hp: 2)),
    (id: "mend", name: "Mend", cost: 1, kind: Skill(target: AllyUnit, effects: [Heal(2)])),
]"#;

pub const MONSTERS: &str = r#"[
    (id: "goblin", name: "goblin", hp: 3, row: Front, target_rule: First, intents: [Attack(damage: 3)]),
    (id: "slime", name: "slime", hp: 5, row: Front, target_rule: First, intents: [Attack(damage: 6)]),
    (id: "archer", name: "archer", hp: 4, row: Back, keywords: [Ranged], target_rule: PreferPlayer, intents: [Attack(damage: 2)]),
    (id: "turtle", name: "turtle", hp: 10, attack: 2, row: Front, keywords: [Counter], target_rule: LowestHp,
        intents: [AddToken(token: Defense(1), to: SelfUnit), Attack(damage: 4)]),
    (id: "glass_turtle", name: "glass_turtle", hp: 2, attack: 2, row: Front, keywords: [Counter], target_rule: First,
        intents: [Attack(damage: 1)]),
    (id: "brute", name: "brute", hp: 20, row: Front, target_rule: First,
        intents: [AddToken(token: Attack(2), to: SelfUnit), Attack(damage: 3)]),
]"#;

pub fn library() -> Arc<CardLibrary> {
    Arc::new(CardLibrary::from_ron(CARDS, MONSTERS).expect("test library parses"))
}

pub fn setup(deck: &[&str], enemies: &[&str]) -> akashic_core::BattleSetup {
    akashic_core::BattleSetup {
        player: akashic_core::PlayerSetup {
            hp: 30,
            max_hp: 30,
            attack: 2,
            row: akashic_core::Row::Back,
        },
        deck: deck.iter().map(|s| s.to_string()).collect(),
        enemies: enemies.iter().map(|s| s.to_string()).collect(),
        config: akashic_core::RulesConfig::default(),
        seed: 1,
        shuffle_deck: false,
    }
}

pub fn battle(deck: &[&str], enemies: &[&str]) -> akashic_core::Battle {
    akashic_core::Battle::new(library(), setup(deck, enemies)).expect("valid setup")
}

/// Battle with a custom setup tweak.
pub fn battle_with(
    deck: &[&str],
    enemies: &[&str],
    tweak: impl FnOnce(&mut akashic_core::BattleSetup),
) -> akashic_core::Battle {
    let mut s = setup(deck, enemies);
    tweak(&mut s);
    akashic_core::Battle::new(library(), s).expect("valid setup")
}

pub fn play(
    b: &mut akashic_core::Battle,
    card: u32,
    row: Option<akashic_core::Row>,
    target: Option<u32>,
) -> Result<Vec<akashic_core::Event>, akashic_core::ActionError> {
    b.apply(akashic_core::Action::PlayCard {
        card: akashic_core::CardInstanceId(card),
        row,
        target: target.map(akashic_core::UnitId),
    })
}

pub fn unit_named<'a>(b: &'a akashic_core::Battle, name: &str) -> &'a akashic_core::Unit {
    b.units()
        .find(|u| u.name == name)
        .unwrap_or_else(|| panic!("no unit {name}"))
}
