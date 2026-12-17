#![allow(dead_code)]

use std::path::PathBuf;

use akashic_agent::sample_battle;
use akashic_core::Battle;

pub fn data_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data"))
}

pub fn battle(seed: u64) -> Battle {
    sample_battle(&data_dir(), seed).expect("sample battle")
}
