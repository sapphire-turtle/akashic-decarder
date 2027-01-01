mod common;

use std::time::Duration;

use akashic_agent::{
    DEFAULT_TIMEOUT, Limits, NUDGE, OpenAiConfig, OpenAiPlayer, Player, PlayerError, Table,
};
use serde_json::{Value, json};

fn tool_call(id: &str, name: &str, arguments: &str) -> Value {
    json!({"choices": [{"message": {"role": "assistant", "content": null,
        "tool_calls": [{"id": id, "type": "function", "function": {"name": name, "arguments": arguments}}]}}]})
}

fn text_reply(text: &str) -> Value {
    json!({"choices": [{"message": {"role": "assistant", "content": text}}]})
}

fn config(base_url: String, api_key: Option<&str>) -> OpenAiConfig {
    OpenAiConfig {
        base_url,
        model: "local".into(),
        api_key: api_key.map(str::to_string),
        timeout: DEFAULT_TIMEOUT,
    }
}

fn table() -> Table {
    Table::new(common::battle(1), 1, Limits::default())
}

#[tokio::test]
async fn tool_calls_reach_the_table() {
    let (url, rec) = common::fake_server(vec![
        (
            200,
            tool_call("call_1", "take_action", r#"{"action":0,"reason":"r"}"#),
        ),
        (200, text_reply("done")),
    ])
    .await;
    let t = table();
    let mut p = OpenAiPlayer::new(config(url, None));
    p.play_turn(&t, "your turn").await.unwrap();
    let log = t.take_log();
    assert_eq!(log.len(), 1);
    assert!(log[0].ok, "{:?}", log[0]);
    assert_eq!(log[0].reason.as_deref(), Some("r"));
    let rec = rec.lock().unwrap();
    assert_eq!(rec.len(), 2);
    let msgs = rec[1].body["messages"].as_array().unwrap();
    let tool_msg = msgs
        .iter()
        .find(|m| m["role"] == "tool")
        .expect("tool message");
    assert_eq!(tool_msg["tool_call_id"], "call_1");
}

#[tokio::test]
async fn request_shape() {
    let (url, rec) =
        common::fake_server(vec![(200, text_reply("hi")), (200, text_reply("hi"))]).await;
    let t = table();
    OpenAiPlayer::new(config(url.clone(), Some("k")))
        .play_turn(&t, "go")
        .await
        .unwrap();
    OpenAiPlayer::new(config(url, None))
        .play_turn(&t, "go")
        .await
        .unwrap();
    let rec = rec.lock().unwrap();
    let r = &rec[0];
    assert_eq!(r.path, "/chat/completions");
    assert_eq!(r.body["model"], "local");
    assert_eq!(r.body["messages"][0]["role"], "system");
    assert_eq!(r.body["messages"][1]["content"], "go");
    let tools = r.body["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(tools.iter().all(|t| t["type"] == "function"));
    assert_eq!(
        r.headers.get("authorization").map(String::as_str),
        Some("Bearer k")
    );
    assert!(!rec[1].headers.contains_key("authorization"));
}

#[tokio::test]
async fn invalid_arguments_become_tool_errors() {
    let (url, rec) = common::fake_server(vec![
        (200, tool_call("c1", "take_action", "{oops")),
        (200, text_reply("sorry")),
    ])
    .await;
    let t = table();
    OpenAiPlayer::new(config(url, None))
        .play_turn(&t, "go")
        .await
        .unwrap();
    let log = t.take_log();
    assert!(!log[0].ok);
    let rec = rec.lock().unwrap();
    let msgs = rec[1].body["messages"].as_array().unwrap();
    let tool_msg = msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert!(
        tool_msg["content"]
            .as_str()
            .unwrap()
            .contains("invalid JSON"),
        "{tool_msg}"
    );
}

#[tokio::test]
async fn http_error_aborts_readably() {
    let (url, _rec) = common::fake_server(vec![(
        500,
        json!({"error": {"message": "model not loaded"}}),
    )])
    .await;
    let t = table();
    let err = OpenAiPlayer::new(config(url, Some("secret-key")))
        .play_turn(&t, "go")
        .await
        .unwrap_err();
    let PlayerError::Backend(m) = err;
    assert!(m.contains("500") && m.contains("model not loaded"), "{m}");
    assert!(!m.contains("secret-key"));
}

#[tokio::test]
async fn nudge_keeps_the_turn_conversation() {
    let (url, rec) = common::fake_server(vec![
        (200, text_reply("thinking")),
        (200, text_reply("still")),
    ])
    .await;
    let t = table();
    t.begin_turn();
    let mut p = OpenAiPlayer::new(config(url, None));
    p.play_turn(&t, "your turn").await.unwrap();
    p.play_turn(&t, NUDGE).await.unwrap();
    let rec = rec.lock().unwrap();
    let msgs = rec[1].body["messages"].as_array().unwrap();
    let roles: Vec<&str> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"], "{msgs:?}");
    assert_eq!(msgs[1]["content"], "your turn");
    assert_eq!(msgs[3]["content"], NUDGE);
}

#[tokio::test]
async fn hung_server_times_out() {
    let url = common::hanging_server().await;
    let t = table();
    let mut cfg = config(url, None);
    cfg.timeout = Duration::from_millis(300);
    let err = tokio::time::timeout(
        Duration::from_secs(10),
        OpenAiPlayer::new(cfg).play_turn(&t, "go"),
    )
    .await
    .expect("the player must give up by itself")
    .unwrap_err();
    let PlayerError::Backend(m) = err;
    assert!(m.contains("timed out"), "{m}");
}

#[test]
fn config_debug_hides_api_key() {
    let cfg = config("http://127.0.0.1:1/v1".into(), Some("sk-openai-secret"));
    let debug = format!("{cfg:?}");
    assert!(!debug.contains("sk-openai-secret"), "{debug}");
    assert!(debug.contains("<hidden>"), "{debug}");
    assert!(debug.contains("127.0.0.1"), "{debug}");
}

#[tokio::test]
async fn tool_call_without_id_aborts() {
    let mut reply = tool_call("call_1", "take_action", r#"{"action":0,"reason":"r"}"#);
    reply["choices"][0]["message"]["tool_calls"][0]
        .as_object_mut()
        .unwrap()
        .remove("id");
    let (url, _rec) = common::fake_server(vec![(200, reply)]).await;
    let t = table();
    let mut p = OpenAiPlayer::new(config(url, None));
    let err = p.play_turn(&t, "your turn").await.unwrap_err();
    let PlayerError::Backend(m) = err;
    assert!(m.contains("no id"), "{m}");
}

#[tokio::test]
async fn invalid_json_arguments_become_a_rejected_call() {
    let (url, _rec) = common::fake_server(vec![
        (200, tool_call("1", "get_card", "{not json")),
        (200, text_reply("done")),
    ])
    .await;
    let mut player = OpenAiPlayer::new(config(url, None));
    let table = Table::new(common::battle(1), 1, Limits::default());
    player.begin_battle(&table).await.unwrap();
    player.play_turn(&table, "go").await.unwrap();
    let log = table.take_log();
    let card = log.iter().find(|c| c.tool == "get_card").expect("logged");
    assert!(!card.ok, "the call must be rejected");
    assert_eq!(card.args, json!({"raw_arguments": "{not json"}));
}
