#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use akashic_core::{CardLibrary, LibrarySources};

pub const CARDS: &str = r#"[
    (id: "spark", name: "Spark", cost: 1, kind: Phenomenon),
    (id: "blizzard", name: "Blizzard", cost: 2, kind: Phenomenon),
    (id: "squire", name: "Squire", cost: 1, kind: Creature(attack: 1, hp: 2)),
    (id: "golem", name: "Golem", cost: 2, kind: Creature(attack: 3, hp: 5)),
    (id: "thorn", name: "Thorn", cost: 1, kind: Creature(attack: 2, hp: 3), keywords: [("counter", None)]),
    (id: "lord", name: "Lord", cost: 2, kind: Creature(attack: 6, hp: 8), keywords: [("upkeep", Some(1))]),
    (id: "bow", name: "Bow", cost: 1, kind: Equipment(attack: 1), keywords: [("ranged", None)]),
    (id: "shield", name: "Shield", cost: 1, kind: Equipment(defense: 2)),
    (id: "potion", name: "Potion", cost: 1, kind: Consumable),
    (id: "guard_up", name: "Guard Up", cost: 1, kind: Alteration),
    (id: "meditate", name: "Meditate", cost: 0, kind: Skill),
    (id: "drain", name: "Drain", cost: 1, kind: Skill),
    (id: "vest", name: "Vest", cost: 1, kind: Equipment(hp: 2)),
    (id: "mend", name: "Mend", cost: 1, kind: Skill),
]"#;

pub const MONSTERS: &str = r#"[
    (id: "goblin", name: "goblin", hp: 3, row: Front, target_rule: First, intents: [Attack(damage: 3)]),
    (id: "slime", name: "slime", hp: 5, row: Front, target_rule: First, intents: [Attack(damage: 6)]),
    (id: "archer", name: "archer", hp: 4, row: Back, keywords: [("ranged", None)], target_rule: PreferPlayer, intents: [Attack(damage: 2)]),
    (id: "turtle", name: "turtle", hp: 10, attack: 2, row: Front, keywords: [("counter", None)], target_rule: LowestHp,
        intents: [AddToken(token: Defense(1), to: SelfUnit), Attack(damage: 4)]),
    (id: "glass_turtle", name: "glass_turtle", hp: 2, attack: 2, row: Front, keywords: [("counter", None)], target_rule: First,
        intents: [Attack(damage: 1)]),
    (id: "brute", name: "brute", hp: 20, row: Front, target_rule: First,
        intents: [AddToken(token: Attack(2), to: SelfUnit), Attack(damage: 3)]),
]"#;

/// Scripts of the one-shot cards in `CARDS`, added by `sources` for each card it defines.
pub const CARD_SCRIPTS: [(&str, &str); 7] = [
    (
        "spark",
        r#"return { target = "enemy_unit", on_play = function(ctx, self, target) ctx:damage(target, 3) end }"#,
    ),
    (
        "blizzard",
        r#"return { target = "all_enemies",
            on_play = function(ctx, self, target) for _, u in ipairs(ctx:enemies(self)) do ctx:damage(u, 2) end end }"#,
    ),
    (
        "potion",
        "return { on_play = function(ctx, self, target) ctx:heal(ctx:player(), 5) end }",
    ),
    (
        "guard_up",
        r#"return { target = "ally_unit", on_play = function(ctx, self, target) ctx:add_token(target, "defense", 2) end }"#,
    ),
    (
        "meditate",
        "return { on_play = function(ctx, self, target) ctx:gain_energy(1) ctx:draw(1) end }",
    ),
    (
        "drain",
        r#"return { target = "enemy_unit",
            on_play = function(ctx, self, target) ctx:damage(target, 2) ctx:heal(ctx:player(), 2) end }"#,
    ),
    (
        "mend",
        r#"return { target = "ally_unit", on_play = function(ctx, self, target) ctx:heal(target, 2) end }"#,
    ),
];

pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every `scripts/<dir>/<id>.lua` under the data dir, keyed `"<dir>/<id>"`.
fn data_scripts(dirs: &[&str]) -> BTreeMap<String, String> {
    let mut scripts = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(data_dir().join("scripts").join(dir)) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "lua") {
                let id = path.file_stem().unwrap().to_string_lossy().into_owned();
                scripts.insert(format!("{dir}/{id}"), read(&path));
            }
        }
    }
    scripts
}

/// The shipped data: `data/*.ron` and every script.
pub fn data_sources() -> LibrarySources {
    LibrarySources {
        cards: read(&data_dir().join("cards.ron")),
        monsters: read(&data_dir().join("monsters.ron")),
        keywords: read(&data_dir().join("keywords.ron")),
        scripts: data_scripts(&["cards", "monsters", "keywords"]),
    }
}

/// Test cards and monsters with the shipped keywords and keyword scripts, plus extra keyword
/// entries (RON, without the list brackets) and extra scripts.
pub fn sources(
    cards: &str,
    monsters: &str,
    extra_keywords: &str,
    scripts: &[(&str, &str)],
) -> LibrarySources {
    let shipped = read(&data_dir().join("keywords.ron"));
    let end = shipped.rfind(']').expect("keywords.ron is a list");
    let keywords = format!("{}{}\n]", &shipped[..end], extra_keywords);
    let mut all = data_scripts(&["keywords"]);
    for (id, src) in CARD_SCRIPTS {
        if cards.contains(&format!("(id: \"{id}\", name: \"")) {
            all.insert(format!("cards/{id}"), src.to_string());
        }
    }
    for (key, src) in scripts {
        all.insert(key.to_string(), src.to_string());
    }
    LibrarySources {
        cards: cards.to_string(),
        monsters: monsters.to_string(),
        keywords,
        scripts: all,
    }
}

/// Pads `deck` with `spark` up to `hand_size`. `Battle::new` refuses a deck that cannot open a
/// full hand, and most tests ask for a two- or three-card deck on purpose.
pub fn pad<'a>(deck: &[&'a str]) -> Vec<&'a str> {
    let mut deck: Vec<&str> = deck.to_vec();
    while deck.len() < akashic_core::RulesConfig::default().hand_size {
        deck.push("spark");
    }
    deck
}

pub fn library() -> Arc<CardLibrary> {
    Arc::new(CardLibrary::load(&sources(CARDS, MONSTERS, "", &[])).expect("test library loads"))
}

pub fn setup(deck: &[&str], enemies: &[&str]) -> akashic_core::BattleSetup {
    setup_with(deck, enemies, akashic_core::RulesConfig::default())
}

/// The same, with a custom rules config.
pub fn setup_with(
    deck: &[&str],
    enemies: &[&str],
    config: akashic_core::RulesConfig,
) -> akashic_core::BattleSetup {
    akashic_core::BattleSetup {
        player: akashic_core::PlayerSetup {
            hp: 30,
            max_hp: 30,
            attack: 2,
            row: akashic_core::Row::Back,
        },
        deck: deck.iter().map(|s| s.to_string()).collect(),
        enemies: enemies.iter().map(|s| s.to_string()).collect(),
        config,
        seed: 1,
        shuffle_deck: false,
    }
}

pub fn battle(deck: &[&str], enemies: &[&str]) -> akashic_core::Battle {
    let mut deck = deck.to_vec();
    while deck.len() < akashic_core::RulesConfig::default().hand_size {
        deck.push("spark");
    }
    akashic_core::Battle::new(library(), setup(&deck, enemies)).expect("valid setup")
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
