//! Text front end: prints the battle and the numbered legal actions, reads one command per line.
//!
//! Commands: a number picks that action; `attack U1>U5 U2>U6` declares custom attacks
//! (and ends the turn); `quit` exits.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use akashic_core::{
    Action, AttackDecl, Battle, BattleSetup, CardLibrary, Phase, PlayerSetup, Row, RulesConfig,
    UnitId, render_text,
};

const DECK: [&str; 10] = [
    "ember",
    "ember",
    "squire",
    "golem",
    "archer_scout",
    "longbow",
    "potion",
    "harden",
    "frost_wind",
    "focus",
];
const ENCOUNTER: [&str; 2] = ["slime", "bandit_archer"];

struct Args {
    seed: u64,
    data: PathBuf,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        seed: 0,
        data: PathBuf::from("data"),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let value = it.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--seed" => args.seed = value.parse().map_err(|_| format!("bad seed: {value}"))?,
            "--data" => args.data = PathBuf::from(value),
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    Ok(args)
}

fn load(args: &Args) -> Result<Battle, String> {
    let read = |name: &str| {
        let path = args.data.join(name);
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let library = CardLibrary::from_ron(&read("cards.ron")?, &read("monsters.ron")?)
        .map_err(|e| e.to_string())?;
    let setup = BattleSetup {
        player: PlayerSetup {
            hp: 40,
            max_hp: 40,
            attack: 2,
            row: Row::Back,
        },
        deck: DECK.iter().map(|s| s.to_string()).collect(),
        enemies: ENCOUNTER.iter().map(|s| s.to_string()).collect(),
        config: RulesConfig::default(),
        seed: args.seed,
        shuffle_deck: true,
    };
    Battle::new(Arc::new(library), setup).map_err(|e| e.to_string())
}

fn describe(battle: &Battle, action: &Action) -> String {
    let unit = |id: &UnitId| {
        battle
            .unit(*id)
            .map_or(format!("U{}", id.0), |u| format!("U{} {}", id.0, u.name))
    };
    match action {
        Action::PlayCard { card, row, target } => {
            let mut s = format!("play [C{}] {}", card.0, battle.card_def(*card).name);
            if let Some(row) = row {
                s += &format!(" to {row:?} row");
            }
            if let Some(t) = target {
                s += &format!(" on {}", unit(t));
            }
            s
        }
        Action::UseStocked { slot, target } => {
            let mut s = format!("use stocked [S{slot}]");
            if let Some(t) = target {
                s += &format!(" on {}", unit(t));
            }
            s
        }
        Action::DeclareAttacks(decls) if decls.is_empty() => {
            "end turn without attacking".to_string()
        }
        Action::DeclareAttacks(decls) => {
            let parts: Vec<String> = decls
                .iter()
                .map(|d| format!("{} > {}", unit(&d.attacker), unit(&d.target)))
                .collect();
            format!("auto attack and end turn: {}", parts.join(", "))
        }
    }
}

fn parse_unit(s: &str) -> Option<UnitId> {
    s.strip_prefix('U')
        .or_else(|| s.strip_prefix('u'))?
        .parse()
        .ok()
        .map(UnitId)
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

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}\nusage: akashic-cli [--seed N] [--data DIR]");
            std::process::exit(2);
        }
    };
    let mut battle = match load(&args) {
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
        let _ = writeln!(out, "\n{}", render_text(&battle));
        if let Phase::Finished(outcome) = battle.phase() {
            let _ = writeln!(out, "Result: {outcome:?}");
            return;
        }
        let actions = battle.legal_actions();
        let _ = writeln!(out, "Actions:");
        for (i, a) in actions.iter().enumerate() {
            let _ = writeln!(out, "  {i}: {}", describe(&battle, a));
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
        } else if let Some(rest) = line.strip_prefix("attack") {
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
