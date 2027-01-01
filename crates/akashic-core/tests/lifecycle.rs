//! Life-cycle hooks (`on_enter`, `on_death`, `on_turn_start`, ...) and keyword statuses.

mod common;

use std::sync::Arc;

use akashic_core::{Action, Battle, CardLibrary, Event, Outcome, Phase, Row, Temporary, UnitId};

fn with(list: &str, extra: &str) -> String {
    let end = list.rfind(']').unwrap();
    format!("{}{extra}\n]", &list[..end])
}

const CARDS: &str = r#"
    (id: "spring", name: "Spring", cost: 1, kind: Creature(attack: 1, hp: 3)),
    (id: "charm", name: "Charm", cost: 0, kind: Equipment(attack: 1)),
    (id: "martyr", name: "Martyr", cost: 1, kind: Creature(attack: 1, hp: 1)),
    (id: "smite", name: "Smite", cost: 0, kind: Phenomenon),
    (id: "troll", name: "Troll", cost: 0, kind: Creature(attack: 1, hp: 10), keywords: [("regen", None)]),
    (id: "weaken", name: "Weaken", cost: 0, kind: Phenomenon),
    (id: "envenom", name: "Envenom", cost: 0, kind: Phenomenon),
    (id: "cure", name: "Cure", cost: 0, kind: Phenomenon),
    (id: "typo", name: "Typo", cost: 0, kind: Phenomenon),
    (id: "tally", name: "Tally", cost: 0, kind: Creature(attack: 0, hp: 4)),"#;

const SCRIPTS: [(&str, &str); 12] = [
    (
        "cards/spring",
        "return { on_enter = function(ctx, self) ctx:gain_energy(1) end }",
    ),
    (
        "cards/charm",
        r#"return { on_enter = function(ctx, self) ctx:add_token(self, "attack", 1) end }"#,
    ),
    (
        "cards/martyr",
        "return { on_death = function(ctx, self) for _, u in ipairs(ctx:enemies(self)) do ctx:damage(u, 99) end end, \n        on_leave = function(ctx, self) ctx:gain_energy(1) end }",
    ),
    (
        "cards/smite",
        r#"return { target = "any_unit", on_play = function(ctx, self, target) ctx:damage(target, 5) end }"#,
    ),
    (
        "cards/weaken",
        r#"return { target = "enemy_unit", on_play = function(ctx, self, target) ctx:add_status(target, "weak", nil, { turns = 1 }) end }"#,
    ),
    (
        "cards/envenom",
        r#"return { target = "enemy_unit", on_play = function(ctx, self, target)
        ctx:add_status(target, "poison", 1) ctx:add_status(target, "poison", 3) end }"#,
    ),
    (
        "cards/cure",
        r#"return { target = "enemy_unit", on_play = function(ctx, self, target)
        ctx:add_status(target, "poison", 1) ctx:remove_status(target, "poison") end }"#,
    ),
    (
        "cards/typo",
        r#"return { target = "enemy_unit", on_play = function(ctx, self, target) ctx:add_status(target, "nope") end }"#,
    ),
    (
        "cards/tally",
        "return { on_turn_end = function(ctx, self) ctx:gain_energy(2) end }",
    ),
    (
        "keywords/regen",
        "return { on_turn_start = function(ctx, self, n) ctx:heal(self, 1) end }",
    ),
    (
        "keywords/weak",
        "return { attack = function(ctx, self, n, value) return value - 2 end }",
    ),
    ("keywords/poison", "return {}"),
];

fn library() -> Arc<CardLibrary> {
    let keywords = r#"(id: "regen", name: "Regen", text: "Regen."), (id: "weak", name: "Weak", text: "Weak."),
        (id: "poison", name: "Poison", param: Some("n"), text: "Poison {n}."),"#;
    let monsters = r#"(id: "regen_mob", name: "regen_mob", hp: 10, row: Front, keywords: [("regen", None)],
        target_rule: First, intents: [Attack(damage: 1)]),"#;
    let sources = common::sources(
        &with(common::CARDS, CARDS),
        &with(common::MONSTERS, monsters),
        keywords,
        &SCRIPTS,
    );
    Arc::new(CardLibrary::load(&sources).expect("test library loads"))
}

fn battle(deck: &[&str], enemies: &[&str]) -> Battle {
    Battle::new(library(), common::setup(deck, enemies)).expect("valid setup")
}

fn end_turn(b: &mut Battle) -> Vec<Event> {
    b.apply(Action::DeclareAttacks(vec![])).unwrap()
}

#[test]
fn on_enter_runs_when_summoned() {
    let mut b = battle(&common::pad(&["spring"]), &["goblin"]);
    common::play(&mut b, 0, Some(Row::Back), None).unwrap();
    assert_eq!(b.energy(), 3 - 1 + 1);
}

#[test]
fn equipment_on_enter_sees_the_wearer() {
    let mut b = battle(&common::pad(&["charm"]), &["goblin"]);
    common::play(&mut b, 0, None, Some(0)).unwrap();
    assert_eq!(b.attack(b.player_id()), 2 + 1 + 1);
}

#[test]
fn on_death_can_kill_in_a_chain() {
    let mut b = battle(&common::pad(&["martyr", "smite"]), &["goblin"]);
    common::play(&mut b, 0, Some(Row::Back), None).unwrap();
    let events = common::play(&mut b, 1, None, Some(2)).unwrap();
    let died: Vec<UnitId> = events
        .iter()
        .filter_map(|e| {
            if let Event::Died { unit } = e {
                Some(*unit)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(died, vec![UnitId(2), UnitId(1)]);
    assert!(matches!(
        b.phase(),
        Phase::Finished(Outcome::Victory { .. })
    ));
}

#[test]
fn on_turn_start_runs_for_the_side() {
    let mut b = battle(&common::pad(&["troll"]), &["goblin"]);
    common::play(&mut b, 0, Some(Row::Front), None).unwrap();
    end_turn(&mut b);
    assert_eq!(
        b.unit(UnitId(2)).unwrap().hp,
        10 - 3 + 1,
        "hit by the goblin, then healed at turn start"
    );

    let mut b = battle(&common::pad(&["spark"]), &["regen_mob"]);
    common::play(&mut b, 0, None, Some(1)).unwrap();
    let events = end_turn(&mut b);
    assert!(
        events.contains(&Event::Healed {
            unit: UnitId(1),
            amount: 1
        }),
        "{events:?}"
    );
    assert_eq!(b.unit(UnitId(1)).unwrap().hp, 10 - 3 + 1);
}

#[test]
fn status_with_duration_expires() {
    let mut b = battle(&common::pad(&["weaken"]), &["goblin"]);
    let goblin = UnitId(1);
    assert_eq!(b.intent_damage(goblin), Some(3));
    common::play(&mut b, 0, None, Some(1)).unwrap();
    assert_eq!(b.intent_damage(goblin), Some(1));
    let events = end_turn(&mut b);
    assert!(
        events.contains(&Event::StatusRemoved {
            unit: goblin,
            keyword: "weak".into()
        }),
        "{events:?}"
    );
    assert_eq!(b.unit(b.player_id()).unwrap().hp, 30 - 1);
    assert_eq!(b.intent_damage(goblin), Some(3));
}

#[test]
fn readding_a_status_replaces_it() {
    let mut b = battle(&common::pad(&["envenom"]), &["slime"]);
    common::play(&mut b, 0, None, Some(1)).unwrap();
    let statuses: Vec<_> = b
        .unit(UnitId(1))
        .unwrap()
        .temporaries
        .iter()
        .filter_map(|t| {
            if let Temporary::Status(s) = t {
                Some((s.keyword.clone(), s.param))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(statuses, vec![("poison".to_string(), Some(3))]);
}

#[test]
fn remove_status_removes_it() {
    let mut b = battle(&common::pad(&["cure"]), &["slime"]);
    let events = common::play(&mut b, 0, None, Some(1)).unwrap();
    assert!(
        events.contains(&Event::StatusRemoved {
            unit: UnitId(1),
            keyword: "poison".into()
        }),
        "{events:?}"
    );
    assert!(b.unit(UnitId(1)).unwrap().temporaries.is_empty());
}

#[test]
fn unknown_status_keyword_is_a_script_error() {
    let mut b = battle(&common::pad(&["typo"]), &["slime"]);
    let events = common::play(&mut b, 0, None, Some(1)).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ScriptError { .. })),
        "{events:?}"
    );
}

/// `on_leave` runs while the dying unit is still on the field, after `on_death`,
/// and before it is removed — so it sees the corpse, not the board without it.
#[test]
fn on_leave_runs_after_on_death_and_before_the_removal() {
    let mut b = battle(&common::pad(&["martyr", "smite"]), &["goblin"]);
    common::play(&mut b, 0, Some(Row::Back), None).unwrap();
    let energy_before = b.energy();
    let events = common::play(&mut b, 1, None, Some(2)).unwrap();
    let died = events
        .iter()
        .position(|e| matches!(e, Event::Died { unit } if *unit == UnitId(1)))
        .expect("the martyr dies");
    let hand_discarded = events
        .iter()
        .position(|e| matches!(e, Event::HandDiscarded(_)))
        .unwrap_or(usize::MAX);
    assert!(died < hand_discarded, "{events:?}");
    assert_eq!(
        b.energy(),
        energy_before + 1,
        "on_leave gained energy: {events:?}"
    );
    assert!(
        b.unit(UnitId(1)).is_none(),
        "the martyr is off the field once on_leave has run"
    );
}

/// `on_turn_end` runs for the player side at the end of the player's turn, before
/// the hand is discarded and the monsters act.
#[test]
fn on_turn_end_runs_for_the_player_side() {
    let mut b = battle(&common::pad(&["tally"]), &["goblin"]);
    common::play(&mut b, 0, Some(Row::Back), None).unwrap();
    let events = end_turn(&mut b);
    assert!(
        events.contains(&Event::EnergyGained(2)),
        "on_turn_end ran for the summoned unit: {events:?}"
    );
}
