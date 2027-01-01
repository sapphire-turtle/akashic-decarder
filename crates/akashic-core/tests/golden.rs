//! Random battles against a golden record, written before the card format changed.
//!
//! The record in `golden/random_battles.txt` proves that moving keywords and effects into
//! scripts changes nothing in play. It is written once, with `AKASHIC_BLESS_GOLDEN=1`, and
//! never re-blessed. Only `project`, `action_text` and the library loading may change, and only
//! to follow a type change.

mod common;

use std::sync::Arc;

use akashic_core::{
    Action, Battle, BattleSetup, CardLibrary, Event, Intent, IntentTarget, PlayerSetup, Row,
    RulesConfig, Token,
};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;

const DECK: [&str; 15] = [
    "ember",
    "frost_wind",
    "squire",
    "golem",
    "archer_scout",
    "thornback",
    "elemental_lord",
    "longbow",
    "iron_shield",
    "potion",
    "bomb",
    "harden",
    "sharpen",
    "focus",
    "drain",
];
const ENCOUNTERS: [[&str; 2]; 4] = [
    ["slime", "goblin"],
    ["goblin", "bandit_archer"],
    ["shell_beetle", "slime"],
    ["shell_beetle", "bandit_archer"],
];
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/random_battles.txt"
);

fn library() -> Arc<CardLibrary> {
    Arc::new(CardLibrary::load(&common::data_sources()).expect("sample data loads"))
}

fn token_text(token: &Token) -> String {
    match token {
        Token::Attack(n) => format!("attack {n:+}"),
        Token::Defense(n) => format!("defense {:+}", *n as i64),
    }
}

/// One line per event, or `None` for an event the record ignores.
fn project(event: &Event) -> Option<String> {
    Some(match event {
        Event::TurnStarted { turn } => format!("turn {turn}"),
        Event::EnergySet(n) => format!("energy {n}"),
        Event::Drew(c) => format!("drew C{}", c.0),
        Event::Reshuffled => "reshuffled".to_string(),
        Event::IntentTelegraphed { unit, intent } => match intent {
            Intent::Attack { damage } => format!("intent U{} attack {damage}", unit.0),
            Intent::AddToken { token, to } => {
                let to = match to {
                    IntentTarget::SelfUnit => "self",
                    IntentTarget::AllAllies => "all_allies",
                };
                format!("intent U{} token {} {to}", unit.0, token_text(token))
            }
            Intent::Ability { ability, target } => format!(
                "intent U{} ability {ability} {}",
                unit.0,
                unit_text(*target)
            ),
        },
        Event::CardPlayed { card, .. } => format!("played C{}", card.0),
        Event::Summoned { unit, row } => format!("summoned U{} {row:?}", unit.0),
        Event::Equipped { card, unit } => format!("equipped C{} U{}", card.0, unit.0),
        Event::Stocked { card, slot } => format!("stocked C{} S{slot}", card.0),
        Event::Attacked {
            attacker,
            target,
            damage,
        } => format!("attacked U{} U{} {damage}", attacker.0, target.0),
        Event::Damaged { unit, amount } => format!("damaged U{} {amount}", unit.0),
        Event::Healed { unit, amount } => format!("healed U{} {amount}", unit.0),
        Event::TokenAdded { unit, token } => format!("token U{} {}", unit.0, token_text(token)),
        Event::EnergyGained(n) => format!("gained energy {n}"),
        Event::Died { unit } => format!("died U{}", unit.0),
        Event::HandDiscarded(cards) => {
            format!(
                "discarded {}",
                cards
                    .iter()
                    .map(|c| format!("C{}", c.0))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        Event::UpkeepPaid(n) => format!("upkeep {n}"),
        Event::BattleEnded(outcome) => format!("ended {outcome:?}"),
        Event::Activated { unit, ability } => format!("activated U{} {ability}", unit.0),
        Event::StatusAdded { unit, keyword } => format!("status U{} +{keyword}", unit.0),
        Event::StatusRemoved { unit, keyword } => format!("status U{} -{keyword}", unit.0),
        Event::ScriptError { hook, message } => format!("SCRIPT ERROR {hook}: {message}"),
        Event::TriggerSkipped { hook } => format!("SKIPPED {hook}"),
    })
}

fn unit_text(target: Option<akashic_core::UnitId>) -> String {
    target.map_or("-".to_string(), |u| format!("U{}", u.0))
}

fn action_text(action: &Action) -> String {
    match action {
        Action::PlayCard { card, row, target } => {
            let row = row.map_or("-".to_string(), |r| format!("{r:?}"));
            format!("play C{} {row} {}", card.0, unit_text(*target))
        }
        Action::UseStocked { slot, target } => format!("use S{slot} {}", unit_text(*target)),
        Action::Activate {
            unit,
            source,
            ability,
            target,
        } => {
            let source = source.map_or("-".to_string(), |c| format!("C{}", c.0));
            format!(
                "activate U{} {source} {ability} {}",
                unit.0,
                unit_text(*target)
            )
        }
        Action::DeclareAttacks(decls) if decls.is_empty() => "attacks none".to_string(),
        Action::DeclareAttacks(decls) => format!(
            "attacks {}",
            decls
                .iter()
                .map(|d| format!("U{}>U{}", d.attacker.0, d.target.0))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

/// A random custom declaration, or `None` when nobody joins.
fn custom_attacks(b: &Battle, rng: &mut ChaCha8Rng) -> Option<Action> {
    let options = b.attack_options();
    if options.is_empty() {
        return None;
    }
    let mut decls = Vec::new();
    for (attacker, targets) in options {
        if rng.random_bool(0.5) && !targets.is_empty() {
            let target = targets[rng.random_range(0..targets.len())];
            decls.push(akashic_core::AttackDecl { attacker, target });
        }
    }
    (!decls.is_empty()).then_some(Action::DeclareAttacks(decls))
}

/// Whether an attack batch (a run of `Attacked` events, then its run of `Damaged` events)
/// damaged one of its own attackers: that is Counter firing.
fn counter_in(events: &[Event]) -> bool {
    let mut i = 0;
    while i < events.len() {
        let mut attackers = Vec::new();
        while let Some(Event::Attacked { attacker, .. }) = events.get(i) {
            attackers.push(*attacker);
            i += 1;
        }
        while let Some(Event::Damaged { unit, .. }) = events.get(i) {
            if attackers.contains(unit) {
                return true;
            }
            i += 1;
        }
        if attackers.is_empty() {
            i += 1;
        }
    }
    false
}

fn play_all() -> (Vec<String>, bool) {
    let lib = library();
    let mut out = Vec::new();
    let mut counter_fired = false;
    for seed in 0..80u64 {
        let enemies = ENCOUNTERS[seed as usize % ENCOUNTERS.len()];
        let setup = BattleSetup {
            player: PlayerSetup {
                hp: 40,
                max_hp: 40,
                attack: 2,
                row: Row::Back,
            },
            deck: DECK.iter().map(|s| s.to_string()).collect(),
            enemies: enemies.iter().map(|s| s.to_string()).collect(),
            config: RulesConfig::default(),
            seed,
            shuffle_deck: true,
        };
        let mut b = Battle::new(lib.clone(), setup).unwrap();
        let mut rng = ChaCha8Rng::seed_from_u64(seed + 10_000);
        out.push(format!("== seed {seed} enemies {}", enemies.join(",")));
        for _ in 0..300 {
            let actions = b.legal_actions();
            if actions.is_empty() {
                break;
            }
            let custom = if rng.random_range(0..4) == 0 {
                custom_attacks(&b, &mut rng)
            } else {
                None
            };
            let action =
                custom.unwrap_or_else(|| actions[rng.random_range(0..actions.len())].clone());
            out.push(format!("> {}", action_text(&action)));
            let events = b
                .apply(action.clone())
                .unwrap_or_else(|e| panic!("seed {seed}: {action:?} rejected: {e}"));
            counter_fired |= counter_in(&events);
            out.extend(events.iter().filter_map(project));
        }
        let units: Vec<String> = b
            .units()
            .map(|u| format!("U{} {}/{}", u.id.0, u.hp, u.max_hp()))
            .collect();
        out.push(format!(
            "end {:?} turn {} units [{}]",
            b.phase(),
            b.turn(),
            units.join(", ")
        ));
    }
    (out, counter_fired)
}

#[test]
fn random_battles_match_the_golden_record() {
    let (lines, counter_fired) = play_all();
    let text = lines.join("\n") + "\n";
    for needle in [
        "upkeep ",
        "equipped ",
        "stocked ",
        "token U",
        "ended Victory",
        "ended Defeat",
    ] {
        assert!(text.contains(needle), "the record never shows `{needle}`");
    }
    assert!(counter_fired, "Counter never fired in the record");

    if std::env::var("AKASHIC_BLESS_GOLDEN").as_deref() == Ok("1") {
        std::fs::create_dir_all(std::path::Path::new(GOLDEN).parent().unwrap()).unwrap();
        std::fs::write(GOLDEN, &text).unwrap();
        return;
    }
    let golden = std::fs::read_to_string(GOLDEN).expect("golden record exists; bless it once");
    let want: Vec<&str> = golden.lines().collect();
    let got: Vec<&str> = text.lines().collect();
    for i in 0..want.len().max(got.len()) {
        if want.get(i) != got.get(i) {
            let from = i.saturating_sub(5);
            let ctx = |v: &[&str]| v[from.min(v.len())..(i + 6).min(v.len())].join("\n");
            panic!(
                "golden record differs at line {}\n--- want\n{}\n--- got\n{}",
                i + 1,
                ctx(&want),
                ctx(&got)
            );
        }
    }
}
