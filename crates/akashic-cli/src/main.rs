//! Text front end.
//!
//! Human mode prints the battle and the numbered legal actions and reads one command per line:
//! a number picks that action; `attack U1>U5 U2>U6` declares custom attacks (and ends the
//! turn); `quit` exits.
//!
//! AI mode (`--player random|openai|acp|anthropic`) plays one or more battles with an AI
//! player and prints a summary.

use std::fs::File;
use std::io::{self, BufRead, BufWriter, Write};
use std::path::PathBuf;

use akashic_agent::{
    AcpPlayer, AnthropicConfig, AnthropicPlayer, BattleResult, Credentials, Limits, OpenAiConfig,
    OpenAiPlayer, Player, RandomPlayer, Summary, describe_action, parse_unit, play_battle,
    sample_battle,
};
use akashic_core::{Action, AttackDecl, Phase, render_human};

const USAGE: &str = "usage:
  akashic-cli [--seed N] [--data DIR]
  akashic-cli --player random|openai|acp|anthropic [--games N] [--seed N] [--data DIR]
              [--log FILE] [--log-prompts]
    openai:    --base-url URL [--model NAME] [--api-key-env NAME]
    acp:       --acp-command \"<agent command line>\"
    anthropic: [--model ID] [--effort low|medium|high|xhigh|max]";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Human,
    Random,
    OpenAi,
    Acp,
    Anthropic,
}

struct Args {
    seed: u64,
    data: PathBuf,
    player: Kind,
    games: Option<u32>,
    log: Option<PathBuf>,
    log_prompts: bool,
    base_url: Option<String>,
    model: Option<String>,
    api_key_env: Option<String>,
    acp_command: Option<String>,
    effort: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        seed: 0,
        data: PathBuf::from("data"),
        player: Kind::Human,
        games: None,
        log: None,
        log_prompts: false,
        base_url: None,
        model: None,
        api_key_env: None,
        acp_command: None,
        effort: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        if arg == "--log-prompts" {
            args.log_prompts = true;
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--seed" => args.seed = value.parse().map_err(|_| format!("bad seed: {value}"))?,
            "--data" => args.data = PathBuf::from(value),
            "--player" => {
                args.player = match value.as_str() {
                    "human" => Kind::Human,
                    "random" => Kind::Random,
                    "openai" => Kind::OpenAi,
                    "acp" => Kind::Acp,
                    "anthropic" => Kind::Anthropic,
                    other => return Err(format!("unknown player: {other}")),
                }
            }
            "--games" => {
                let n: u32 = value
                    .parse()
                    .map_err(|_| format!("bad game count: {value}"))?;
                if n == 0 {
                    return Err("--games must be at least 1".into());
                }
                args.games = Some(n);
            }
            "--log" => args.log = Some(PathBuf::from(value)),
            "--base-url" => args.base_url = Some(value),
            "--model" => args.model = Some(value),
            "--api-key-env" => args.api_key_env = Some(value),
            "--acp-command" => args.acp_command = Some(value),
            "--effort" => args.effort = Some(value),
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    match args.player {
        Kind::Human if args.games.is_some() || args.log.is_some() => {
            return Err("--games and --log need an AI --player".into());
        }
        Kind::OpenAi if args.base_url.is_none() => {
            return Err("--player openai needs --base-url".into());
        }
        Kind::Acp if args.acp_command.is_none() => {
            return Err("--player acp needs --acp-command".into());
        }
        _ => {}
    }
    Ok(args)
}

fn parse_attack(rest: &str) -> Result<Action, String> {
    let decls = rest
        .split_whitespace()
        .map(|pair| {
            let (a, t) = pair
                .split_once('>')
                .ok_or_else(|| format!("expected U<a>>U<t>, got {pair}"))?;
            match (parse_unit(a), parse_unit(t)) {
                (Some(attacker), Some(target)) => Ok(AttackDecl { attacker, target }),
                _ => Err(format!("bad unit in {pair}")),
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Action::DeclareAttacks(decls))
}

#[tokio::main]
async fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}\n{USAGE}");
            std::process::exit(2);
        }
    };
    if args.player == Kind::Human {
        human(&args);
    } else if let Err(e) = ai(&args).await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn make_player(args: &Args) -> Result<Box<dyn Player>, String> {
    Ok(match args.player {
        Kind::Human => unreachable!("human mode does not use a player"),
        Kind::Random => Box::new(RandomPlayer::new(args.seed)),
        Kind::OpenAi => {
            let api_key = match &args.api_key_env {
                Some(name) => {
                    let key = std::env::var(name)
                        .map_err(|_| format!("environment variable {name} is not set"))?;
                    if key.trim().is_empty() {
                        return Err(format!("environment variable {name} is empty"));
                    }
                    Some(key)
                }
                None => None,
            };
            Box::new(OpenAiPlayer::new(OpenAiConfig {
                base_url: args.base_url.clone().unwrap_or_default(),
                model: args.model.clone().unwrap_or_else(|| "default".into()),
                api_key,
                timeout: akashic_agent::DEFAULT_TIMEOUT,
            }))
        }
        Kind::Acp => Box::new(
            AcpPlayer::spawn_command(args.acp_command.as_deref().unwrap_or_default())
                .await
                .map_err(|e| e.to_string())?,
        ),
        Kind::Anthropic => {
            let mut cfg = AnthropicConfig {
                effort: args.effort.clone(),
                ..AnthropicConfig::default()
            };
            if let Some(model) = &args.model {
                cfg.model = model.clone();
            }
            Box::new(AnthropicPlayer::new(cfg, Credentials::resolve()?))
        }
    })
}

async fn ai(args: &Args) -> Result<(), String> {
    // Fail early on bad data, before starting an agent or spending tokens.
    sample_battle(&args.data, args.seed)?;
    let mut log = match &args.log {
        Some(path) => Some(BufWriter::new(
            File::create(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )),
        None => None,
    };
    let mut player = make_player(args).await?;
    let mut summary = Summary::default();
    let games = args.games.unwrap_or(1);
    for i in 0..games {
        let seed = args.seed + u64::from(i);
        let battle = sample_battle(&args.data, seed)?;
        let report = play_battle(battle, seed, player.as_mut(), Limits::default()).await;
        let result = match &report.result {
            BattleResult::Victory { player_hp } => format!("victory with {player_hp} HP"),
            BattleResult::Defeat => "defeat".to_string(),
            BattleResult::Aborted(reason) => format!("aborted ({reason})"),
        };
        println!("game {i} seed {seed}: {result} in {} turns", report.turns);
        if let Some(w) = log.as_mut() {
            let mut write =
                |line: String| writeln!(w, "{line}").map_err(|e| format!("writing the log: {e}"));
            if args.log_prompts {
                for (turn, prompt) in &report.prompts {
                    write(
                        serde_json::json!({"seed": seed, "turn": turn, "prompt": prompt})
                            .to_string(),
                    )?;
                }
            }
            for record in &report.log {
                write(serde_json::to_string(record).map_err(|e| e.to_string())?)?;
            }
        }
        summary.add(&report);
    }
    if let Some(mut w) = log {
        w.flush().map_err(|e| format!("writing the log: {e}"))?;
    }
    print!("\n{}", summary.render());
    Ok(())
}

fn human(args: &Args) {
    let mut battle = match sample_battle(&args.data, args.seed) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = io::stdout();
    loop {
        let _ = writeln!(out, "\n{}", render_human(&battle));
        if let Phase::Finished(outcome) = battle.phase() {
            let _ = writeln!(out, "Result: {outcome:?}");
            return;
        }
        let actions = battle.legal_actions();
        let _ = writeln!(out, "Actions:");
        for (i, a) in actions.iter().enumerate() {
            let _ = writeln!(out, "  {i}: {}", describe_action(&battle, a));
        }
        let _ = writeln!(out, "  attack U<a>>U<t> ...: custom attacks | quit");
        let _ = write!(out, "> ");
        let _ = out.flush();
        let Some(Ok(line)) = lines.next() else {
            let _ = writeln!(out, "\nInput closed.");
            return;
        };
        let line = line.trim();
        let action = if line == "quit" {
            return;
        } else if let Some(rest) = line
            .strip_prefix("attack")
            .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace))
        {
            parse_attack(rest)
        } else {
            line.parse::<usize>()
                .ok()
                .and_then(|i| actions.get(i).cloned())
                .ok_or_else(|| format!("unknown command: {line}"))
        };
        match action.and_then(|a| battle.apply(a).map_err(|e| e.to_string())) {
            Ok(_) => {}
            Err(e) => {
                let _ = writeln!(out, "Error: {e}");
            }
        }
    }
}
