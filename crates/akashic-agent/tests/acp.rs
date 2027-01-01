//! The ACP player against an in-process fake agent that speaks raw JSON-RPC frames.

mod common;

use std::time::Duration;

use agent_client_protocol::{Channel, TransportFrame};
use akashic_agent::{AcpPlayer, BattleResult, Limits, Player, PlayerError, Table, play_battle};
use futures::StreamExt;
use serde_json::{Value, json};

fn send(peer: &Channel, message: Value) {
    peer.tx
        .unbounded_send(TransportFrame::Single(
            serde_json::from_value(message).unwrap(),
        ))
        .unwrap();
}

async fn receive(peer: &mut Channel) -> Value {
    let TransportFrame::Single(message) = peer.rx.next().await.expect("frame") else {
        panic!("single frame")
    };
    serde_json::to_value(message).unwrap()
}

/// Receive the next message that is a request with this method, answering nothing else.
async fn expect_request(peer: &mut Channel, method: &str) -> Value {
    let msg = receive(peer).await;
    assert_eq!(msg["method"], method, "{msg}");
    msg
}

fn mcp_meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}})
}

/// Handshake: initialize and session/new. Returns the session/new params.
async fn handshake(peer: &mut Channel) -> Value {
    let init = expect_request(peer, "initialize").await;
    send(
        peer,
        json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1,
        "agentCapabilities": {"mcpCapabilities": {"acp": true}}}}),
    );
    let new = expect_request(peer, "session/new").await;
    send(
        peer,
        json!({"jsonrpc": "2.0", "id": new["id"], "result": {"sessionId": "s1"}}),
    );
    new["params"].clone()
}

/// Call a tool on the client's MCP server over ACP; returns the MCP result.
async fn call_tool(
    peer: &mut Channel,
    server_id: &Value,
    n: u32,
    name: &str,
    args: Value,
) -> Value {
    let id = format!("tool-{n}");
    send(
        peer,
        json!({"jsonrpc": "2.0", "id": id, "method": "mcp/message", "params": {
        "serverId": server_id, "requestId": id, "method": "tools/call",
        "params": {"_meta": mcp_meta(), "name": name, "arguments": args}}}),
    );
    let response = receive(peer).await;
    assert_eq!(response["id"], id, "{response}");
    response["result"]["result"].clone()
}

async fn with_timeout<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), f)
        .await
        .expect("timed out")
}

#[tokio::test]
async fn agent_tool_call_reaches_the_table() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            let params = handshake(&mut peer).await;
            let servers = params["mcpServers"].as_array().unwrap().clone();
            assert_eq!(servers.len(), 1, "{params}");
            assert_eq!(servers[0]["name"], "akashic");
            let server_id = servers[0]["serverId"].clone();
            let prompt = expect_request(&mut peer, "session/prompt").await;
            assert!(
                prompt["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("your turn")
            );
            let result = call_tool(
                &mut peer,
                &server_id,
                1,
                "take_action",
                json!({"action": 0, "reason": "acp"}),
            )
            .await;
            assert_eq!(result["isError"], false, "{result}");
            assert!(
                result["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("Turn"),
                "{result}"
            );
            send(
                &peer,
                json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
            );
            peer
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let table = Table::new(common::battle(1), 1, Limits::default());
        player.begin_battle(&table).await.unwrap();
        player.play_turn(&table, "It is your turn").await.unwrap();
        let log = table.take_log();
        assert_eq!(log.len(), 1);
        assert!(log[0].ok, "{:?}", log[0]);
        assert_eq!(log[0].reason.as_deref(), Some("acp"));
        agent.await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn tools_are_listed() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            let params = handshake(&mut peer).await;
            let server_id = params["mcpServers"][0]["serverId"].clone();
            let prompt = expect_request(&mut peer, "session/prompt").await;
            send(&peer, json!({"jsonrpc": "2.0", "id": "list", "method": "mcp/message", "params": {
                "serverId": server_id, "requestId": "list", "method": "tools/list", "params": {"_meta": mcp_meta()}}}));
            let response = receive(&mut peer).await;
            let names: Vec<String> = response["result"]["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect();
            assert_eq!(names, ["get_board", "take_action", "declare_attacks", "get_card", "get_keyword"], "{response}");
            assert!(response["result"]["result"]["tools"][1]["inputSchema"].is_object());
            send(&peer, json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
            peer
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let table = Table::new(common::battle(1), 1, Limits::default());
        player.begin_battle(&table).await.unwrap();
        player.play_turn(&table, "go").await.unwrap();
        agent.await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn permission_requests_are_refused() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            handshake(&mut peer).await;
            let prompt = expect_request(&mut peer, "session/prompt").await;
            send(&peer, json!({"jsonrpc": "2.0", "id": "perm", "method": "session/request_permission", "params": {
                "sessionId": "s1", "toolCall": {"toolCallId": "t1"},
                "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]}}));
            let response = receive(&mut peer).await;
            assert_eq!(response["id"], "perm");
            assert_eq!(response["result"]["outcome"]["outcome"], "cancelled", "{response}");
            send(&peer, json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
            peer
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let table = Table::new(common::battle(1), 1, Limits::default());
        player.begin_battle(&table).await.unwrap();
        player.play_turn(&table, "go").await.unwrap();
        agent.await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn prompt_error_is_backend_error() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            handshake(&mut peer).await;
            let prompt = expect_request(&mut peer, "session/prompt").await;
            send(&peer, json!({"jsonrpc": "2.0", "id": prompt["id"], "error": {"code": -32603, "message": "agent crashed"}}));
            peer
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let table = Table::new(common::battle(1), 1, Limits::default());
        player.begin_battle(&table).await.unwrap();
        let err = player.play_turn(&table, "go").await.unwrap_err();
        let PlayerError::Backend(m) = err;
        assert!(m.contains("agent crashed"), "{m}");
        let _peer = agent.await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn acp_plays_a_battle() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        tokio::spawn(async move {
            let params = handshake(&mut peer).await;
            let server_id = params["mcpServers"][0]["serverId"].clone();
            let mut n = 0;
            loop {
                let Some(TransportFrame::Single(msg)) = peer.rx.next().await else { return };
                let msg = serde_json::to_value(msg).unwrap();
                if msg["method"] != "session/prompt" {
                    continue;
                }
                n += 1;
                call_tool(&mut peer, &server_id, n, "take_action", json!({"action": 0, "reason": "first"})).await;
                send(&peer, json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"stopReason": "end_turn"}}));
            }
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let report = play_battle(common::battle(1), 1, &mut player, Limits::default()).await;
        assert!(matches!(report.result, BattleResult::Victory { .. } | BattleResult::Defeat), "{:?}", report.result);
    })
    .await;
}

/// Read frames until a `session/cancel` notification arrives.
async fn expect_cancel(peer: &mut Channel) {
    loop {
        let msg = receive(peer).await;
        if msg["method"] == "session/cancel" {
            assert_eq!(msg["params"]["sessionId"], "s1", "{msg}");
            return;
        }
    }
}

#[tokio::test]
async fn abort_cancels_the_agent_prompt() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            let params = handshake(&mut peer).await;
            let server_id = params["mcpServers"][0]["serverId"].clone();
            let prompt = expect_request(&mut peer, "session/prompt").await;
            for n in 0..4 {
                call_tool(&mut peer, &server_id, n, "get_board", json!({})).await;
            }
            // A looping agent never ends its prompt by itself: the client must cancel it.
            expect_cancel(&mut peer).await;
            send(&peer, json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "cancelled"}}));
            peer
        });
        let mut player = AcpPlayer::connect(transport).await.unwrap();
        let limits = Limits { calls_per_battle: 3, ..Limits::default() };
        let report = play_battle(common::battle(1), 1, &mut player, limits).await;
        match report.result {
            BattleResult::Aborted(reason) => assert!(reason.contains("call cap"), "{reason}"),
            other => panic!("{other:?}"),
        }
        agent.await.unwrap();
    })
    .await;
}

#[tokio::test]
async fn hung_prompt_times_out_and_cancels() {
    with_timeout(async {
        let (transport, mut peer) = Channel::duplex();
        let agent = tokio::spawn(async move {
            handshake(&mut peer).await;
            expect_request(&mut peer, "session/prompt").await;
            expect_cancel(&mut peer).await;
            peer
        });
        let mut player = AcpPlayer::connect(transport)
            .await
            .unwrap()
            .with_timeout(Duration::from_millis(300));
        let table = Table::new(common::battle(1), 1, Limits::default());
        player.begin_battle(&table).await.unwrap();
        let err = player.play_turn(&table, "go").await.unwrap_err();
        let PlayerError::Backend(m) = err;
        assert!(m.contains("timed out"), "{m}");
        agent.await.unwrap();
    })
    .await;
}
