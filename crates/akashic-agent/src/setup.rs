use std::path::Path;
use std::sync::Arc;

use akashic_core::{Battle, BattleSetup, CardLibrary, PlayerSetup, Row, RulesConfig};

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

/// The sample battle used by the CLI and the tests: a fixed starting deck against two monsters.
pub fn sample_battle(data_dir: &Path, seed: u64) -> Result<Battle, String> {
    let read = |name: &str| {
        let path = data_dir.join(name);
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let library = CardLibrary::from_ron(&read("cards.ron")?, &read("monsters.ron")?)
        .map_err(|e| e.to_string())?;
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
