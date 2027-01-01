mod common;

use std::time::Duration;

use akashic_agent::{
    AnthropicConfig, AnthropicPlayer, Credentials, DEFAULT_TIMEOUT, Limits, NUDGE, Player,
    PlayerError, SYSTEM_PROMPT, Table,
};
use serde_json::{Value, json};

fn config(base_url: String, effort: Option<&str>) -> AnthropicConfig {
    AnthropicConfig {
        model: "claude-opus-5-5".into(),
        effort: effort.map(str::to_string),
        base_url,
        timeout: DEFAULT_TIMEOUT,
    }
}

fn text_reply(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn"})
}

fn table() -> Table {
    Table::new(common::battle(1), 1, Limits::default())
}

#[tokio::test]
async fn request_shape() {
    let (url, rec) =
        common::fake_server(vec![(200, text_reply("ok")), (200, text_reply("ok"))]).await;
    let t = table();
    AnthropicPlayer::new(
        config(url.clone(), None),
        Credentials::ApiKey("key-1".into()),
    )
    .play_turn(&t, "go")
    .await
    .unwrap();
    AnthropicPlayer::new(
        config(url, Some("low")),
        Credentials::Bearer("tok-1".into()),
    )
    .play_turn(&t, "go")
    .await
    .unwrap();
    let rec = rec.lock().unwrap();
    let a = &rec[0];
    assert_eq!(a.path, "/v1/messages");
    assert_eq!(a.body["model"], "claude-opus-5-5");
    assert_eq!(a.body["max_tokens"], 16000);
    assert_eq!(a.body["system"][0]["text"], SYSTEM_PROMPT);
    assert_eq!(a.body["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(a.body["fallbacks"], "default");
    assert_eq!(a.body["messages"][0]["role"], "user");
    assert_eq!(a.body["tools"].as_array().unwrap().len(), 5);
    assert!(a.body["tools"][1]["input_schema"].is_object());
    assert!(a.body.get("thinking").is_none());
    assert!(a.body.get("output_config").is_none());
    assert!(a.body.get("tool_choice").is_none());
    assert_eq!(a.headers["anthropic-version"], "2026-10-21");
    assert_eq!(
        a.headers["anthropic-beta"],
        "server-side-fallback-2026-07-01"
    );
    assert_eq!(a.headers["x-api-key"], "key-1");
    assert!(!a.headers.contains_key("authorization"));
    let b = &rec[1];
    assert_eq!(b.body["output_config"]["effort"], "low");
    assert_eq!(b.headers["authorization"], "Bearer tok-1");
    assert!(!b.headers.contains_key("x-api-key"));
}

#[tokio::test]
async fn tool_use_round_trip() {
    let first = json!({"content": [
        {"type": "thinking", "thinking": "", "signature": "sig-abc"},
        {"type": "tool_use", "id": "toolu_1", "name": "take_action", "input": {"action": 0, "reason": "r"}}
    ], "stop_reason": "tool_use"});
    let (url, rec) =
        common::fake_server(vec![(200, first.clone()), (200, text_reply("done"))]).await;
    let t = table();
    AnthropicPlayer::new(config(url, None), Credentials::ApiKey("k".into()))
        .play_turn(&t, "go")
        .await
        .unwrap();
    let log = t.take_log();
    assert_eq!(log.len(), 1);
    assert!(log[0].ok);
    let rec = rec.lock().unwrap();
    let msgs = rec[1].body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[1]["content"], first["content"]);
    assert_eq!(msgs[2]["role"], "user");
    let results = msgs[2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["type"], "tool_result");
    assert_eq!(results[0]["tool_use_id"], "toolu_1");
    assert_eq!(results[0]["is_error"], false);
}

#[tokio::test]
async fn refusal_ends_the_ai_part() {
    let (url, rec) = common::fake_server(vec![(
        200,
        json!({"content": [], "stop_reason": "refusal"}),
    )])
    .await;
    let t = table();
    AnthropicPlayer::new(config(url, None), Credentials::ApiKey("k".into()))
        .play_turn(&t, "go")
        .await
        .unwrap();
    assert!(t.take_log().is_empty());
    assert_eq!(rec.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn http_error_aborts_without_secret() {
    let body = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
    let (url, _rec) = common::fake_server(vec![(401, body)]).await;
    let t = table();
    let err = AnthropicPlayer::new(
        config(url, None),
        Credentials::ApiKey("sk-very-secret".into()),
    )
    .play_turn(&t, "go")
    .await
    .unwrap_err();
    let PlayerError::Backend(m) = err;
    assert!(m.contains("401") && m.contains("invalid x-api-key"), "{m}");
    assert!(!m.contains("sk-very-secret"));
}

#[test]
fn credentials_debug_hides_secret() {
    assert!(!format!("{:?}", Credentials::ApiKey("sk-secret".into())).contains("sk-secret"));
    assert!(!format!("{:?}", Credentials::Bearer("tok-secret".into())).contains("tok-secret"));
}

#[tokio::test]
async fn nudge_keeps_the_turn_conversation() {
    let text = json!({"content": [{"type": "text", "text": "hmm"}], "stop_reason": "end_turn"});
    let refusal = json!({"content": [], "stop_reason": "refusal"});
    let (url, rec) =
        common::fake_server(vec![(200, text.clone()), (200, refusal), (200, text)]).await;
    let t = table();
    t.begin_turn();
    let mut p = AnthropicPlayer::new(config(url, None), Credentials::ApiKey("k".into()));
    p.play_turn(&t, "your turn").await.unwrap();
    p.play_turn(&t, NUDGE).await.unwrap();
    p.play_turn(&t, NUDGE).await.unwrap();
    let rec = rec.lock().unwrap();
    let msgs = rec[1].body["messages"].as_array().unwrap();
    let roles: Vec<&str> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "user"], "{msgs:?}");
    assert_eq!(msgs[0]["content"], "your turn");
    // After a refusal the next nudge joins the last user message: roles keep alternating.
    let msgs = rec[2].body["messages"].as_array().unwrap();
    let roles: Vec<&str> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "user"], "{msgs:?}");
    assert!(
        msgs[2].to_string().matches("Your turn is not over").count() == 2,
        "{msgs:?}"
    );
}

#[tokio::test]
async fn hung_server_times_out() {
    let url = common::hanging_server().await;
    let t = table();
    let mut cfg = config(url, None);
    cfg.timeout = Duration::from_millis(300);
    let err = tokio::time::timeout(
        Duration::from_secs(10),
        AnthropicPlayer::new(cfg, Credentials::ApiKey("k".into())).play_turn(&t, "go"),
    )
    .await
    .expect("the player must give up by itself")
    .unwrap_err();
    let PlayerError::Backend(m) = err;
    assert!(m.contains("timed out"), "{m}");
}
