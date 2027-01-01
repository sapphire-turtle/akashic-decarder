//! A player backed by the Anthropic Messages API (raw HTTP: there is no official Rust SDK).

use std::fmt;

use serde_json::{Value, json};

use crate::http::{client, post_json};
use crate::player::{BoxFuture, Player, PlayerError};
use crate::prompt::SYSTEM_PROMPT;
use crate::table::{Table, tool_specs};

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// How to authenticate. `Debug` never prints the secret.
#[derive(Clone)]
pub enum Credentials {
    ApiKey(String),
    Bearer(String),
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credentials::ApiKey(_) => f.write_str("ApiKey(<hidden>)"),
            Credentials::Bearer(_) => f.write_str("Bearer(<hidden>)"),
        }
    }
}

impl Credentials {
    /// `ANTHROPIC_API_KEY`, then `ANTHROPIC_AUTH_TOKEN`, then the `ant auth login` sign-in.
    pub fn resolve() -> Result<Self, String> {
        let env = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        if let Some(key) = env("ANTHROPIC_API_KEY") {
            return Ok(Credentials::ApiKey(key));
        }
        if let Some(token) = env("ANTHROPIC_AUTH_TOKEN") {
            return Ok(Credentials::Bearer(token));
        }
        let hint = "set ANTHROPIC_API_KEY or run `ant auth login`";
        let output = std::process::Command::new("ant")
            .args(["auth", "print-credentials", "--access-token"])
            .output()
            .map_err(|_| format!("no Anthropic credentials: {hint}"))?;
        let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !output.status.success() || token.is_empty() {
            return Err(format!("no Anthropic credentials: {hint}"));
        }
        Ok(Credentials::Bearer(token))
    }
}

#[derive(Clone, Debug)]
pub struct AnthropicConfig {
    pub model: String,
    pub effort: Option<String>,
    /// `https://api.anthropic.com` (tests point it elsewhere).
    pub base_url: String,
    /// Per request.
    pub timeout: std::time::Duration,
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.into(),
            effort: None,
            base_url: "https://api.anthropic.com".into(),
            timeout: crate::player::DEFAULT_TIMEOUT,
        }
    }
}

/// The request body for one step of a turn.
pub fn anthropic_request(cfg: &AnthropicConfig, messages: &[Value]) -> Value {
    let tools: Vec<Value> = tool_specs()
        .into_iter()
        .map(
            |t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}),
        )
        .collect();
    let mut body = json!({
        "model": cfg.model,
        "max_tokens": 16000,
        "system": [{"type": "text", "text": SYSTEM_PROMPT, "cache_control": {"type": "ephemeral"}}],
        "tools": tools,
        "messages": messages,
        "fallbacks": "default",
    });
    if let Some(effort) = &cfg.effort {
        body["output_config"] = json!({"effort": effort});
    }
    body
}

pub struct AnthropicPlayer {
    client: reqwest::Client,
    cfg: AnthropicConfig,
    creds: Credentials,
    /// The conversation of the current turn and its turn number. Kept across
    /// nudges, dropped when the turn changes.
    conversation: Option<(u32, Vec<Value>)>,
}

impl AnthropicPlayer {
    pub fn new(cfg: AnthropicConfig, creds: Credentials) -> Self {
        Self {
            client: client(cfg.timeout),
            cfg,
            creds,
            conversation: None,
        }
    }

    async fn turn(&mut self, table: &Table, prompt: &str) -> Result<(), PlayerError> {
        let url = format!("{}/v1/messages", self.cfg.base_url.trim_end_matches('/'));
        let turn = table.turn();
        let messages = match &mut self.conversation {
            Some((t, messages)) if *t == turn => messages,
            slot => &mut slot.insert((turn, Vec::new())).1,
        };
        push_user_text(messages, prompt);
        loop {
            let mut request = self
                .client
                .post(&url)
                .header("anthropic-version", API_VERSION)
                .header("anthropic-beta", FALLBACK_BETA);
            request = match &self.creds {
                Credentials::ApiKey(key) => request.header("x-api-key", key),
                Credentials::Bearer(token) => request.bearer_auth(token),
            };
            let reply = post_json(request, &anthropic_request(&self.cfg, messages)).await?;
            if reply["stop_reason"] == "refusal" {
                return Ok(());
            }
            let content = reply["content"].clone();
            let uses: Vec<Value> = content
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter(|b| b["type"] == "tool_use")
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            // Pass the assistant content back unchanged (thinking blocks included).
            messages.push(json!({"role": "assistant", "content": content}));
            if uses.is_empty() {
                return Ok(());
            }
            let results: Vec<Value> = uses
                .iter()
                .map(|u| {
                    let r = table.call(u["name"].as_str().unwrap_or(""), &u["input"]);
                    json!({"type": "tool_result", "tool_use_id": u["id"], "content": r.text, "is_error": r.is_error})
                })
                .collect();
            messages.push(json!({"role": "user", "content": results}));
            if table.turn_over() || table.aborted().is_some() {
                return Ok(());
            }
        }
    }
}

/// Add text as a user turn. After a refusal the last message is already a user
/// turn; the text joins it, so roles keep alternating.
fn push_user_text(messages: &mut Vec<Value>, text: &str) {
    if let Some(last) = messages.last_mut().filter(|m| m["role"] == "user") {
        let block = json!({"type": "text", "text": text});
        match &mut last["content"] {
            Value::Array(blocks) => blocks.push(block),
            content => *content = json!([{"type": "text", "text": content.take()}, block]),
        }
        return;
    }
    messages.push(json!({"role": "user", "content": text}));
}

impl Player for AnthropicPlayer {
    fn begin_battle<'a>(&'a mut self, _table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>> {
        self.conversation = None;
        Box::pin(async { Ok(()) })
    }

    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(self.turn(table, prompt))
    }
}
