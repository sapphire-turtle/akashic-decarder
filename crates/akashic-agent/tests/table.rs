mod common;

use akashic_agent::{Limits, Table, tool_specs};
use akashic_core::Action;
use serde_json::json;

fn table(limits: Limits) -> Table {
    Table::new(common::battle(1), 1, limits)
}

fn play_index(_t: &Table) -> usize {
    let b = common::battle(1);
    b.legal_actions().iter().position(|a| matches!(a, Action::PlayCard { .. })).expect("a playable card")
}

#[test]
fn get_board_lists_numbered_actions() {
    let t = table(Limits::default());
    let r = t.call("get_board", &json!({}));
    assert!(!r.is_error);
    assert!(r.text.contains("Turn 1"), "{}", r.text);
    assert!(r.text.contains("  0: "), "{}", r.text);
}

#[test]
fn take_action_plays_and_returns_board() {
    let t = table(Limits::default());
    let before = t.board();
    let i = play_index(&t);
    let r = t.call("take_action", &json!({"action": i, "reason": "test"}));
    assert!(!r.is_error, "{}", r.text);
    assert_ne!(before, t.board());
    assert!(r.text.contains("Turn 1"));
}

#[test]
fn bad_arguments_are_rejected() {
    let t = table(Limits::default());
    let before = t.board();
    let r = t.call("take_action", &json!({"action": "zero"}));
    assert!(r.is_error);
    assert_eq!(before, t.board());
    assert!(t.call("take_action", &json!({"action": 999})).is_error);
    assert!(t.call("declare_attacks", &json!({"attacks": [{"attacker": "U0", "target": "U99"}]})).is_error);
    assert!(t.call("declare_attacks", &json!({})).is_error);
    assert!(t.call("fly", &json!({})).is_error);
}

#[test]
fn three_rejections_fall_back() {
    let t = table(Limits::default());
    t.begin_turn();
    t.call("take_action", &json!({"action": 999}));
    t.call("take_action", &json!({"action": 999}));
    let r = t.call("take_action", &json!({"action": 999}));
    assert!(r.is_error);
    assert!(r.text.contains("auto attack"), "{}", r.text);
    assert!(t.turn_over());
    assert_eq!(t.stats().fallbacks, 1);
}

#[test]
fn call_cap_per_turn() {
    let t = table(Limits { calls_per_turn: 2, ..Limits::default() });
    t.begin_turn();
    assert!(!t.call("get_board", &json!({})).is_error);
    assert!(!t.call("get_board", &json!({})).is_error);
    assert!(t.call("get_board", &json!({})).is_error);
}

#[test]
fn battle_cap_aborts() {
    let t = table(Limits { calls_per_battle: 2, ..Limits::default() });
    t.begin_turn();
    t.call("get_board", &json!({}));
    t.call("get_board", &json!({}));
    t.call("get_board", &json!({}));
    assert!(t.aborted().is_some());
}

#[test]
fn reason_and_args_are_logged() {
    let t = table(Limits::default());
    t.begin_turn();
    t.call("take_action", &json!({"action": 0, "reason": "why"}));
    let log = t.take_log();
    assert_eq!(log[0].tool, "take_action");
    assert_eq!(log[0].reason.as_deref(), Some("why"));
    assert_eq!(log[0].seed, 1);
}

#[test]
fn declare_attacks_ends_the_turn() {
    let t = table(Limits::default());
    t.begin_turn();
    let r = t.call("declare_attacks", &json!({"attacks": [], "reason": "pass"}));
    assert!(!r.is_error, "{}", r.text);
    assert!(t.turn_over());
}

#[test]
fn calls_after_battle_over_say_so() {
    let t = table(Limits::default());
    // End turns without attacking until the player loses.
    for _ in 0..200 {
        if t.call("declare_attacks", &json!({"attacks": []})).text.contains("Battle over") {
            break;
        }
    }
    let r = t.call("get_board", &json!({}));
    assert!(r.is_error);
    assert!(r.text.contains("battle over"), "{}", r.text);
}

#[test]
fn tool_specs_are_closed_schemas() {
    let specs = tool_specs();
    let names: Vec<_> = specs.iter().map(|s| s.name).collect();
    assert_eq!(names, ["get_board", "take_action", "declare_attacks"]);
    for s in &specs {
        assert_eq!(s.parameters["additionalProperties"], json!(false), "{}", s.name);
    }
}
