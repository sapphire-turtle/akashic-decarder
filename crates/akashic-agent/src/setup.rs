use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use akashic_core::{
    Battle, BattleSetup, CardLibrary, LibrarySources, PlayerSetup, Row, RulesConfig,
};

const DECK: [&str; 10] = [
    "ember",
    "ember",
    "squire",
    "golem",
    "archer_scout",
    "longbow",
    "potion",
    "harden",
    "frost_wind",
    "focus",
];
const ENCOUNTER: [&str; 2] = ["slime", "bandit_archer"];

/// Loads a card library from a data directory: `cards.ron`, `monsters.ron`, `keywords.ron`
/// and every `scripts/{cards,monsters,keywords}/<id>.lua`.
pub fn load_library(data_dir: &Path) -> Result<CardLibrary, String> {
    let read =
        |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let mut scripts = BTreeMap::new();
    for dir in ["cards", "monsters", "keywords"] {
        let path = data_dir.join("scripts").join(dir);
        let entries = match std::fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut files: Vec<_> = entries
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        files.sort_by_key(|e| e.path());
        for entry in files {
            let file = entry.path();
            if file.extension().is_some_and(|e| e == "lua")
                && let Some(id) = file.file_stem().and_then(|s| s.to_str())
            {
                scripts.insert(format!("{dir}/{id}"), read(&file)?);
            }
        }
    }
    let sources = LibrarySources {
        cards: read(&data_dir.join("cards.ron"))?,
        monsters: read(&data_dir.join("monsters.ron"))?,
        keywords: read(&data_dir.join("keywords.ron"))?,
        scripts,
    };
    CardLibrary::load(&sources).map_err(|e| e.to_string())
}

/// The sample battle used by the CLI and the tests: a fixed starting deck against two monsters.
pub fn sample_battle(data_dir: &Path, seed: u64) -> Result<Battle, String> {
    let library = load_library(data_dir)?;
    let setup = BattleSetup {
        player: PlayerSetup {
            hp: 40,
            max_hp: 40,
            attack: 2,
            row: Row::Back,
        },
        deck: DECK.iter().map(|s| s.to_string()).collect(),
        enemies: ENCOUNTER.iter().map(|s| s.to_string()).collect(),
        config: RulesConfig::default(),
        seed,
        shuffle_deck: true,
    };
    Battle::new(Arc::new(library), setup).map_err(|e| e.to_string())
}
