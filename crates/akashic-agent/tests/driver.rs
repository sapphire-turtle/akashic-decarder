mod common;

use akashic_agent::{
    BattleReport, BattleResult, BoxFuture, Limits, Player, PlayerError, RandomPlayer,
    ScriptedPlayer, Summary, Table, play_battle,
};
use serde_json::json;

#[tokio::test]
async fn random_player_finishes_battles() {
    for seed in 0..20 {
        let mut p = RandomPlayer::new(seed);
        let r = play_battle(common::battle(seed), seed, &mut p, Limits::default()).await;
        assert!(
            matches!(
                r.result,
                BattleResult::Victory { .. } | BattleResult::Defeat
            ),
            "seed {seed}: {:?}",
            r.result
        );
        assert_eq!(
            r.log.iter().filter(|c| !c.fallback).count() as u32,
            r.calls,
            "seed {seed}"
        );
    }
}

#[tokio::test]
async fn silent_player_is_nudged_then_falls_back() {
    let mut p = ScriptedPlayer::new(vec![Vec::new(); 3000]);
    let r = play_battle(common::battle(1), 1, &mut p, Limits::default()).await;
    assert!(
        matches!(
            r.result,
            BattleResult::Victory { .. } | BattleResult::Defeat
        ),
        "{:?}",
        r.result
    );
    assert_eq!(r.nudges, 2 * r.turns, "{r:?}");
    assert_eq!(r.fallbacks, r.turns);
    assert!(r.log[0].fallback);
}

#[tokio::test]
async fn script_exhausted_aborts() {
    let mut p = ScriptedPlayer::new(vec![]);
    let r = play_battle(common::battle(1), 1, &mut p, Limits::default()).await;
    assert!(
        matches!(r.result, BattleResult::Aborted(_)),
        "{:?}",
        r.result
    );
}

struct Looker;
impl Player for Looker {
    fn begin_battle<'a>(&'a mut self, _table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async { Ok(()) })
    }
    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        _prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(async move {
            for _ in 0..10 {
                table.call("get_board", &json!({}));
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn battle_cap_aborts() {
    let limits = Limits {
        calls_per_battle: 5,
        ..Limits::default()
    };
    let r = play_battle(common::battle(1), 1, &mut Looker, limits).await;
    match r.result {
        BattleResult::Aborted(reason) => assert!(reason.contains("call cap"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

fn report(result: BattleResult) -> BattleReport {
    BattleReport {
        seed: 0,
        result,
        turns: 3,
        calls: 4,
        rejected: 1,
        nudges: 0,
        fallbacks: 0,
        log: Vec::new(),
        prompts: Vec::new(),
    }
}

#[test]
fn summary_counts_aborted_separately() {
    let mut s = Summary::default();
    s.add(&report(BattleResult::Victory { player_hp: 10 }));
    s.add(&report(BattleResult::Defeat));
    s.add(&report(BattleResult::Aborted("x".into())));
    let text = s.render();
    assert!(text.contains("games: 3"), "{text}");
    assert!(text.contains("victories: 1"), "{text}");
    assert!(text.contains("aborted: 1"), "{text}");
    assert!(text.contains("avg HP left on victory: 10.0"), "{text}");
}
