//! A player backed by an external agent over ACP. The table is offered to the
//! agent as an MCP server over ACP (`mcp/message`), so the agent plays through
//! the same three tools as the API backends.

use std::str::FromStr;

use agent_client_protocol::mcp_server::{
    McpOutcome, McpRequest, McpRequestContext, McpServer, McpService,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::util::MatchDispatch;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ContentChunk, InitializeRequest, McpError,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    SessionNotification, SessionUpdate,
};
use agent_client_protocol::v1::{ActiveSession, SessionMessage};
use agent_client_protocol::{AcpAgent, Agent, BoxFuture as AcpFuture, Client, ConnectTo, NullRun};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use crate::player::DEFAULT_TIMEOUT;

use crate::player::{BoxFuture, Player, PlayerError};
use crate::table::{Table, tool_specs};

const MCP_VERSION: &str = "2026-07-28";

/// The table as an MCP service: `server/discover`, `tools/list`, `tools/call`.
struct TableService(Table);

impl McpService<Agent> for TableService {
    fn execute(
        &self,
        request: McpRequest,
        _: McpRequestContext<Agent>,
    ) -> AcpFuture<'static, Result<McpOutcome, agent_client_protocol::Error>> {
        let outcome = mcp_outcome(
            &self.0,
            &request.method,
            request.params.map(Value::Object).unwrap_or(Value::Null),
        );
        Box::pin(async move { Ok(outcome) })
    }
}

fn mcp_outcome(table: &Table, method: &str, params: Value) -> McpOutcome {
    match method {
        "server/discover" | "initialize" => McpOutcome::Result(json!({
            "supportedVersions": [MCP_VERSION],
            "protocolVersion": MCP_VERSION,
            "serverInfo": {"name": "akashic", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"tools": {}},
            "instructions": "Akashic Decarder battle tools. Your turn ends when you declare attacks."
        })),
        "ping" => McpOutcome::Result(json!({})),
        "tools/list" => McpOutcome::Result(json!({
            "tools": tool_specs().into_iter().map(|t| json!({
                "name": t.name, "description": t.description, "inputSchema": t.parameters
            })).collect::<Vec<_>>()
        })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = match &params["arguments"] {
                Value::Null => json!({}),
                other => other.clone(),
            };
            let result = table.call(name, &args);
            McpOutcome::Result(json!({
                "content": [{"type": "text", "text": result.text}],
                "isError": result.is_error
            }))
        }
        other => McpOutcome::Error(McpError::new(-32601, format!("method not found: {other}"))),
    }
}

enum Command {
    NewSession {
        table: Table,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Prompt {
        text: String,
        abort: watch::Receiver<bool>,
        timeout: std::time::Duration,
        reply: oneshot::Sender<Result<String, String>>,
    },
}

/// An ACP agent driven by the game. One session per battle.
pub struct AcpPlayer {
    commands: mpsc::Sender<Command>,
    timeout: std::time::Duration,
    /// Agent message text of the last turn, for the log.
    pub last_message: String,
}

impl AcpPlayer {
    /// Start the agent from a command line, e.g. `"sapphire-agent acp"`.
    pub async fn spawn_command(command_line: &str) -> Result<Self, PlayerError> {
        let agent = AcpAgent::from_str(command_line)
            .map_err(|e| PlayerError::Backend(format!("cannot start the agent: {e}")))?;
        Self::connect(agent).await
    }

    /// Connect over any transport (a spawned process, or an in-memory channel in tests).
    pub async fn connect(transport: impl ConnectTo<Client> + 'static) -> Result<Self, PlayerError> {
        let (commands, mut rx) = mpsc::channel::<Command>(1);
        let (ready_tx, ready_rx) = oneshot::channel::<Result<(), String>>();
        tokio::spawn(async move {
            let result = Client
                .v1()
                .name("akashic-decarder")
                .connect_with(transport, async move |cx| {
                    // No client capabilities: no file system, no terminal.
                    if let Err(e) = cx
                        .send_request(InitializeRequest::new(ProtocolVersion::V1))
                        .block_task()
                        .await
                    {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return Ok(());
                    }
                    let _ = ready_tx.send(Ok(()));
                    let mut session: Option<(ActiveSession<'static, Agent>, tempfile::TempDir)> =
                        None;
                    while let Some(command) = rx.recv().await {
                        match command {
                            Command::NewSession { table, reply } => {
                                session = None;
                                let started = async {
                                    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                                    let server = McpServer::new_service(
                                        "akashic",
                                        TableService(table),
                                        NullRun,
                                    );
                                    let setup = cx
                                        .build_session(dir.path())
                                        .with_mcp_server(server)
                                        .map_err(|e| e.to_string())?
                                        .block_task()
                                        .start_session()
                                        .await
                                        .map_err(|e| e.to_string())?;
                                    Ok::<_, String>((setup.session, dir))
                                }
                                .await;
                                let _ = reply.send(started.map(|s| {
                                    session = Some(s);
                                }));
                            }
                            Command::Prompt {
                                text,
                                abort,
                                timeout,
                                reply,
                            } => {
                                let result = match session.as_mut() {
                                    Some((s, _)) => prompt(s, text, abort, timeout).await,
                                    None => Err("no session".to_string()),
                                };
                                // A cancelled session is not reused: its prompt may still be running.
                                if let Ok(PromptEnd::Cancelled) | Err(_) = &result {
                                    session = None;
                                }
                                let _ = reply.send(result.map(|end| match end {
                                    PromptEnd::Done(text) => text,
                                    PromptEnd::Cancelled => String::new(),
                                }));
                            }
                        }
                    }
                    Ok(())
                })
                .await;
            if let Err(e) = result {
                eprintln!("ACP connection ended: {e}");
            }
        });
        match ready_rx.await {
            Ok(Ok(())) => Ok(Self {
                commands,
                timeout: DEFAULT_TIMEOUT,
                last_message: String::new(),
            }),
            Ok(Err(e)) => Err(PlayerError::Backend(format!(
                "agent initialize failed: {e}"
            ))),
            Err(_) => Err(PlayerError::Backend(
                "agent disconnected during initialize".into(),
            )),
        }
    }

    /// Limit how long one prompt may take (default [`DEFAULT_TIMEOUT`]). On timeout the
    /// prompt is cancelled and the battle aborts.
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn new_session(&mut self, table: &Table) -> Result<(), PlayerError> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::NewSession {
            table: table.clone(),
            reply,
        })
        .await?;
        rx.await
            .map_err(|_| disconnected())?
            .map_err(|e| PlayerError::Backend(format!("session/new failed: {e}")))
    }

    async fn prompt(&mut self, table: &Table, text: &str) -> Result<(), PlayerError> {
        let (reply, rx) = oneshot::channel();
        let command = Command::Prompt {
            text: text.to_string(),
            abort: table.abort_signal(),
            timeout: self.timeout,
            reply,
        };
        self.send(command).await?;
        let message = rx
            .await
            .map_err(|_| disconnected())?
            .map_err(|e| PlayerError::Backend(format!("prompt failed: {e}")))?;
        self.last_message = message;
        Ok(())
    }

    async fn send(&self, command: Command) -> Result<(), PlayerError> {
        self.commands
            .send(command)
            .await
            .map_err(|_| disconnected())
    }
}

fn disconnected() -> PlayerError {
    PlayerError::Backend("agent disconnected".into())
}

enum PromptEnd {
    /// The agent ended its prompt turn; its message text.
    Done(String),
    /// The battle was aborted and the prompt cancelled.
    Cancelled,
}

/// Send one prompt and read the session until its response. Permission requests
/// are refused; agent message text is collected. When the battle is aborted, or
/// the prompt runs past `timeout`, the prompt is cancelled (`session/cancel`).
async fn prompt(
    session: &mut ActiveSession<'static, Agent>,
    text: String,
    mut abort: watch::Receiver<bool>,
    timeout: std::time::Duration,
) -> Result<PromptEnd, String> {
    session.send_prompt(text).map_err(|e| e.to_string())?;
    let mut output = String::new();
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let reason = loop {
        let message = tokio::select! {
            message = session.read_update() => message.map_err(|e| e.to_string())?,
            _ = abort.wait_for(|aborted| *aborted) => break None,
            _ = &mut deadline => break Some(format!("timed out after {}s", timeout.as_secs_f32())),
        };
        match message {
            SessionMessage::PromptResponse(response) => {
                response.map_err(|e| e.to_string())?;
                return Ok(PromptEnd::Done(output));
            }
            SessionMessage::Message(dispatch) => {
                MatchDispatch::new(dispatch.into_raw())
                    .if_request(async |_req: RequestPermissionRequest, responder| {
                        responder.respond(RequestPermissionResponse::new(
                            RequestPermissionOutcome::Cancelled,
                        ))
                    })
                    .await
                    .if_notification(async |notification: SessionNotification| {
                        if let SessionUpdate::AgentMessageChunk(ContentChunk {
                            content: ContentBlock::Text(t),
                            ..
                        }) = notification.update
                        {
                            output.push_str(&t.text);
                        }
                        Ok(())
                    })
                    .await
                    .otherwise_ignore()
                    .map_err(|e| e.to_string())?;
            }
            _ => {}
        }
    };
    let cancel = CancelNotification::new(session.session_id().clone());
    let _ = session.connection().send_notification(cancel);
    match reason {
        None => Ok(PromptEnd::Cancelled),
        Some(reason) => Err(reason),
    }
}

impl Player for AcpPlayer {
    fn begin_battle<'a>(&'a mut self, table: &'a Table) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(self.new_session(table))
    }

    fn play_turn<'a>(
        &'a mut self,
        table: &'a Table,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<(), PlayerError>> {
        Box::pin(self.prompt(table, prompt))
    }
}
