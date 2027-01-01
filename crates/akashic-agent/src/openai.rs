//! A player backed by an OpenAI-compatible Chat Completions API (llama.cpp, vLLM, OpenRouter, ...).

use serde_json::{Value, json};

use crate::http::{client, post_json};
use crate::player::{BoxFuture, Player, PlayerError};
use crate::prompt::SYSTEM_PROMPT;
use crate::table::{Table, tool_specs};

#[derive(Clone)]
pub struct OpenAiConfig {
    /// Up to and including the version segment, e.g. `http://192.168.1.10:8080/v1`.
    pub base_url: String,
    pub model: String,
    /// Sent as a bearer token when set.
    pub api_key: Option<String>,
    /// Per request.
    pub timeout: std::time::Duration,
}

/// `Debug` never prints the API key, as [`crate::anthropic::Credentials`] does.
impl std::fmt::Debug for OpenAiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "<hidden>"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// The tools in Chat Completions format.
pub fn openai_tools() -> Value {
    Value::Array(
        tool_specs()
            .into_iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect(),
    )
}

pub struct OpenAiPlayer {
    client: reqwest::Client,
    cfg: OpenAiConfig,
    /// The conversation of the current turn and its turn number. Kept across
    /// nudges, dropped when the turn changes.
    conversation: Option<(u32, Vec<Value>)>,
}

impl OpenAiPlayer {
    pub fn new(cfg: OpenAiConfig) -> Self {
        Self {
            client: client(cfg.timeout),
            cfg,
            conversation: None,
        }
    }

    async fn turn(&mut self, table: &Table, prompt: &str) -> Result<(), PlayerError> {
        let url = format!(
            "{}/chat/completions",
            self.cfg.base_url.trim_end_matches('/')
        );
        let tools = openai_tools();
        let turn = table.turn();
        let messages = match &mut self.conversation {
            Some((t, messages)) if *t == turn => messages,
            slot => {
                let start = vec![json!({"role": "system", "content": SYSTEM_PROMPT})];
                &mut slot.insert((turn, start)).1
            }
        };
        messages.push(json!({"role": "user", "content": prompt}));
        loop {
            let body = json!({"model": self.cfg.model, "messages": messages, "tools": tools});
            let mut request = self.client.post(&url);
            if let Some(key) = &self.cfg.api_key {
                request = request.bearer_auth(key);
            }
            let reply = post_json(request, &body).await?;
            let message = reply["choices"][0]["message"].clone();
            if !message.is_object() {
                return Err(PlayerError::Backend(
                    "the response has no choices[0].message".into(),
                ));
            }
            let calls = message["tool_calls"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            messages.push(message);
            if calls.is_empty() {
                return Ok(());
            }
            for call in calls {
                let id = match call["id"].as_str() {
                    Some(id) if !id.is_empty() => id.to_string(),
                    _ => {
                        return Err(PlayerError::Backend(
                            "a tool call has no id; the reply cannot be echoed back".into(),
                        ));
                    }
                };
                let name = call["function"]["name"].as_str().unwrap_or("");
                let raw = &call["function"]["arguments"];
                // Most servers send arguments as a JSON string; accept an object too.
                let args = match raw {
                    Value::String(s) if s.trim().is_empty() => Ok(json!({})),
                    Value::String(s) => serde_json::from_str::<Value>(s),
                    Value::Null => Ok(json!({})),
                    other => Ok(other.clone()),
                };
                let content = match args {
                    Ok(args) => table.call(name, &args).text,
                    Err(e) => {
                        let invalid = json!({"raw_arguments": raw});
                        table.call(name, &invalid);
                        format!("Rejected: invalid JSON in the arguments: {e}")
                    }
                };
                messages.push(json!({"role": "tool", "tool_call_id": id, "content": content}));
            }
            if table.turn_over() || table.aborted().is_some() {
                return Ok(());
            }
        }
    }
}

impl Player for OpenAiPlayer {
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
