//! The table: one battle exposed as tools, with per-turn and per-battle limits.

use std::sync::{Arc, Mutex, MutexGuard};

use akashic_core::{
    Action, AttackDecl, Battle, Phase, UnitId, card_info, keyword_info, render_text,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::prompt::{actions_text, describe_action, fence_game_data};

/// Limits that keep a looping AI from stalling a battle or running up a bill.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Rejected calls in one turn before the table plays the auto attack.
    pub errors_per_turn: u32,
    /// Calls in one turn before further calls are rejected.
    pub calls_per_turn: u32,
    /// Calls in one battle before the battle is aborted.
    pub calls_per_battle: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            errors_per_turn: 3,
            calls_per_turn: 30,
            calls_per_battle: 300,
        }
    }
}

/// A tool as offered to a model: name, description and JSON Schema of the arguments.
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

/// The three tools every backend offers.
pub fn tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "get_board",
            description: "Show the board and the numbered actions you can take now.",
            parameters: json!({"type": "object", "properties": {}, "additionalProperties": false}),
        },
        ToolSpec {
            name: "take_action",
            description: "Take one of the numbered actions listed with the board. Returns the new board.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "integer", "description": "The number of the action in the list."},
                    "reason": {"type": "string", "description": "One short sentence: why this action."}
                },
                "required": ["action", "reason"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "declare_attacks",
            description: "Declare all your attacks at once and end your turn. Units are written U<number>, as on the board. An empty list ends the turn without attacking.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "attacks": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "attacker": {"type": "string", "description": "Your attacking unit, e.g. U1."},
                                "target": {"type": "string", "description": "The enemy unit it attacks, e.g. U5."}
                            },
                            "required": ["attacker", "target"],
                            "additionalProperties": false
                        }
                    },
                    "reason": {"type": "string", "description": "One short sentence: why these attacks."}
                },
                "required": ["attacks", "reason"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "get_card",
            description: "Show a card's full definition: stats, keywords and its Lua script. 'card' is a unit (U3), a card in your hand (C2), a stocked card (S0) or a card id.",
            parameters: json!({
                "type": "object",
                "properties": {"card": {"type": "string", "description": "U<n>, C<n>, S<n> or a card id."}},
                "required": ["card"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: "get_keyword",
            description: "Show a keyword's definition: its parameter and its Lua script.",
            parameters: json!({
                "type": "object",
                "properties": {"keyword": {"type": "string", "description": "The keyword id, e.g. ranged."}},
                "required": ["keyword"],
                "additionalProperties": false
            }),
        },
    ]
}

/// What a tool call returns to the model.
#[derive(Clone, Debug)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

/// One line of the decision log.
#[derive(Clone, Debug, Serialize)]
pub struct CallRecord {
    pub seed: u64,
    pub turn: u32,
    pub tool: String,
    pub args: Value,
    pub reason: Option<String>,
    pub ok: bool,
    pub error: Option<String>,
    pub fallback: bool,
}

/// Counters over a whole battle.
#[derive(Clone, Copy, Debug, Default)]
pub struct TableStats {
    pub calls: u32,
    pub rejected: u32,
    pub fallbacks: u32,
}

struct State {
    battle: Battle,
    seed: u64,
    limits: Limits,
    turn_start: u32,
    turn_calls: u32,
    turn_errors: u32,
    stats: TableStats,
    aborted: Option<String>,
    abort_signal: watch::Sender<bool>,
    log: Vec<CallRecord>,
    /// The player's message text outside tool calls, with its turn number.
    messages: Vec<(u32, String)>,
}

/// One battle shared by the driver and a player. Cloning shares the same battle.
#[derive(Clone)]
pub struct Table {
    inner: Arc<Mutex<State>>,
}

/// Parse `U3` (or `u3`, or `3`) into a unit id.
pub fn parse_unit(s: &str) -> Option<UnitId> {
    let s = s.trim();
    let digits = s
        .strip_prefix('U')
        .or_else(|| s.strip_prefix('u'))
        .unwrap_or(s);
    digits.parse().ok().map(UnitId)
}

impl Table {
    pub fn new(battle: Battle, seed: u64, limits: Limits) -> Self {
        let turn = battle.turn();
        let state = State {
            battle,
            seed,
            limits,
            turn_start: turn,
            turn_calls: 0,
            turn_errors: 0,
            stats: TableStats::default(),
            aborted: None,
            abort_signal: watch::Sender::new(false),
            log: Vec::new(),
            messages: Vec::new(),
        };
        Self {
            inner: Arc::new(Mutex::new(state)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run one tool call. Never panics on bad input: bad calls return an error result.
    pub fn call(&self, tool: &str, args: &Value) -> ToolResult {
        self.lock().call(tool, args)
    }

    /// The board text and the numbered actions.
    pub fn board(&self) -> String {
        self.lock().board()
    }

    /// Mark the start of a turn; `turn_over` compares against it.
    pub fn begin_turn(&self) {
        let mut s = self.lock();
        s.turn_start = s.battle.turn();
        s.reset_turn_counters();
    }

    /// True once the turn that began at `begin_turn` has ended, or the battle is over.
    pub fn turn_over(&self) -> bool {
        let s = self.lock();
        matches!(s.battle.phase(), Phase::Finished(_)) || s.battle.turn() != s.turn_start
    }

    /// Play the auto-attack plan, which ends the turn. Logged as a fallback.
    pub fn play_fallback(&self) {
        self.lock().fallback();
    }

    pub fn phase(&self) -> Phase {
        self.lock().battle.phase()
    }

    /// How many actions are listed right now.
    pub fn action_count(&self) -> usize {
        self.lock().battle.legal_actions().len()
    }

    pub fn turn(&self) -> u32 {
        self.lock().battle.turn()
    }

    /// Set when the battle's call cap was exceeded.
    /// The engine fault that ended the battle, if one did.
    pub fn fault(&self) -> Option<String> {
        self.lock().battle.fault().map(str::to_string)
    }

    pub fn aborted(&self) -> Option<String> {
        self.lock().aborted.clone()
    }

    /// Becomes `true` when the battle is aborted, so a backend can stop its agent.
    pub fn abort_signal(&self) -> watch::Receiver<bool> {
        self.lock().abort_signal.subscribe()
    }

    pub fn stats(&self) -> TableStats {
        self.lock().stats
    }

    /// Take the log collected so far.
    pub fn take_log(&self) -> Vec<CallRecord> {
        std::mem::take(&mut self.lock().log)
    }

    /// Record the player's message text outside tool calls, for display.
    pub fn record_message(&self, text: &str) {
        let turn = self.lock().battle.turn();
        self.lock().messages.push((turn, text.to_string()));
    }

    /// Take the message text collected so far, with its turn number.
    pub fn take_messages(&self) -> Vec<(u32, String)> {
        std::mem::take(&mut self.lock().messages)
    }

    /// The numbered actions, as one line per action: the number and its description.
    pub fn actions_text(&self) -> String {
        let battle = &self.lock().battle;
        crate::prompt::actions_text(battle, &battle.legal_actions())
    }
}

impl State {
    fn board(&self) -> String {
        let actions = self.battle.legal_actions();
        fence_game_data(&format!(
            "{}\n{}",
            render_text(&self.battle),
            actions_text(&self.battle, &actions)
        ))
    }

    fn reset_turn_counters(&mut self) {
        self.turn_calls = 0;
        self.turn_errors = 0;
    }

    fn finished(&self) -> bool {
        matches!(self.battle.phase(), Phase::Finished(_))
    }

    fn record(&mut self, tool: &str, args: &Value, error: Option<String>, fallback: bool) {
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_string);
        self.log.push(CallRecord {
            seed: self.seed,
            turn: self.battle.turn(),
            tool: tool.to_string(),
            args: args.clone(),
            reason,
            ok: error.is_none(),
            error,
            fallback,
        });
    }

    fn call(&mut self, tool: &str, args: &Value) -> ToolResult {
        self.stats.calls += 1;
        self.turn_calls += 1;
        if let Some(reason) = &self.aborted {
            return err(format!("the battle was aborted: {reason}"));
        }
        if self.stats.calls > self.limits.calls_per_battle {
            let reason = format!(
                "call cap of {} per battle reached",
                self.limits.calls_per_battle
            );
            self.aborted = Some(reason.clone());
            self.abort_signal.send_replace(true);
            self.record(tool, args, Some(reason.clone()), false);
            return err(format!("{reason}; the battle is aborted"));
        }
        if self.finished() {
            self.stats.rejected += 1;
            self.record(tool, args, Some("battle over".into()), false);
            return err("battle over".into());
        }
        if self.battle.turn() != self.turn_start {
            // The turn ended (declared attacks or fallback) earlier in this batch of calls.
            // Never play a stale call on the next turn, whose action list the model has not seen.
            self.stats.rejected += 1;
            self.record(tool, args, Some("turn over".into()), false);
            return err("Rejected: turn over. Wait for your next turn.".into());
        }
        let result = if self.turn_calls > self.limits.calls_per_turn {
            Err(format!(
                "call cap of {} per turn reached",
                self.limits.calls_per_turn
            ))
        } else {
            self.run(tool, args)
        };
        match result {
            Ok(text) => {
                self.record(tool, args, None, false);
                ToolResult {
                    text,
                    is_error: false,
                }
            }
            Err(reason) => {
                self.stats.rejected += 1;
                self.turn_errors += 1;
                self.record(tool, args, Some(reason.clone()), false);
                if self.turn_errors >= self.limits.errors_per_turn {
                    self.fallback();
                    return err(format!(
                        "Rejected: {reason}\nToo many rejected calls: the auto attack was played and your turn is over.\n\n{}",
                        self.board()
                    ));
                }
                err(format!("Rejected: {reason}"))
            }
        }
    }

    fn run(&mut self, tool: &str, args: &Value) -> Result<String, String> {
        match tool {
            "get_board" => Ok(self.board()),
            "get_card" => {
                let card = args
                    .get("card")
                    .and_then(Value::as_str)
                    .ok_or("'card' must be a string such as U3, C2 or ember")?;
                card_info(&self.battle, card).map(|t| fence_game_data(&t))
            }
            "get_keyword" => {
                let keyword = args
                    .get("keyword")
                    .and_then(Value::as_str)
                    .ok_or("'keyword' must be a keyword id")?;
                keyword_info(self.battle.library(), keyword).map(|t| fence_game_data(&t))
            }
            "take_action" => {
                let index = match args.get("action") {
                    Some(Value::Number(n)) => n.as_u64(),
                    Some(Value::String(s)) => s.trim().parse().ok(),
                    _ => None,
                }
                .ok_or("'action' must be the number of a listed action")?;
                let actions = self.battle.legal_actions();
                let action = actions.get(index as usize).cloned().ok_or_else(|| {
                    format!(
                        "there is no action {index}; the list has {} actions",
                        actions.len()
                    )
                })?;
                self.apply(action)
            }
            "declare_attacks" => {
                let list = args
                    .get("attacks")
                    .and_then(Value::as_array)
                    .ok_or("'attacks' must be a list of {attacker, target}")?;
                let decls = list
                    .iter()
                    .map(|item| {
                        let unit = |key: &str| {
                            item.get(key)
                                .and_then(Value::as_str)
                                .and_then(parse_unit)
                                .ok_or_else(|| format!("each attack needs '{key}' written like U1"))
                        };
                        Ok(AttackDecl {
                            attacker: unit("attacker")?,
                            target: unit("target")?,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                self.apply(Action::DeclareAttacks(decls))
            }
            other => Err(format!("unknown tool '{other}'")),
        }
    }

    fn apply(&mut self, action: Action) -> Result<String, String> {
        let ends_turn = matches!(action, Action::DeclareAttacks(_));
        let turn = self.battle.turn();
        self.battle.apply(action).map_err(|e| e.to_string())?;
        if let Phase::Finished(outcome) = self.battle.phase() {
            return Ok(format!("Battle over: {outcome:?}"));
        }
        let head = if ends_turn {
            "Attacks resolved. The enemies took their turn.\n"
        } else if self.battle.turn() != turn {
            "Turn over.\n"
        } else {
            ""
        };
        Ok(format!("{head}{}", self.board()))
    }

    fn fallback(&mut self) {
        if self.finished() {
            return;
        }
        let actions = self.battle.legal_actions();
        let plan = actions
            .iter()
            .find(|a| matches!(a, Action::DeclareAttacks(d) if !d.is_empty()))
            .or_else(|| {
                actions
                    .iter()
                    .find(|a| matches!(a, Action::DeclareAttacks(_)))
            })
            .cloned()
            .unwrap_or(Action::DeclareAttacks(Vec::new()));
        let args = json!({"action": describe_action(&self.battle, &plan)});
        let error = self.battle.apply(plan).err().map(|e| e.to_string());
        self.stats.fallbacks += 1;
        self.record("auto_attack", &args, error, true);
    }
}

fn err(text: String) -> ToolResult {
    ToolResult {
        text,
        is_error: true,
    }
}
