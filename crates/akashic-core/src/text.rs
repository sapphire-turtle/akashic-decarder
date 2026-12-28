//! The board as text, for AIs (`render_text`: card scripts, never human text) and for humans
//! (`render_human`: card text, never scripts). Flavor text is shown to neither.

use std::fmt::Write;

use crate::{
    Battle, CardDef, CardKind, CardLibrary, ENEMY_SIDE, Intent, IntentTarget, KeywordRef,
    PLAYER_SIDE, Phase, Row, SideId, TargetKind, Temporary, Token, Unit, strip_comments,
};

/// The board for an AI: hand and stock cards carry their comment-stripped scripts.
pub fn render_text(battle: &Battle) -> String {
    render(battle, View::Ai)
}

/// The board for a human: the same layout, with each card's human text instead of scripts.
pub fn render_human(battle: &Battle) -> String {
    render(battle, View::Human)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Ai,
    Human,
}

fn render(battle: &Battle, view: View) -> String {
    let mut out = String::new();
    let max = battle.config().max_energy;
    let _ = writeln!(
        out,
        "Turn {} | Energy: {}/{}",
        battle.turn(),
        battle.energy(),
        max
    );
    if let Phase::Finished(outcome) = battle.phase() {
        let _ = writeln!(out, "Battle over: {outcome:?}");
    }
    render_side(&mut out, battle, ENEMY_SIDE, "Enemies");
    render_side(&mut out, battle, PLAYER_SIDE, "Your side");

    let _ = writeln!(out, "Hand:");
    if battle.hand().is_empty() {
        let _ = writeln!(out, "  (empty)");
    }
    for &card in battle.hand() {
        let def = battle.card_def(card);
        let head = format!("[C{}] {} (cost {})", card.0, def.name, def.cost);
        card_line(&mut out, battle, def, &head, view);
    }
    let _ = writeln!(
        out,
        "Stock ({}/{}):",
        battle.stock().len(),
        battle.config().stock_slots
    );
    for (slot, &card) in battle.stock().iter().enumerate() {
        let def = battle.card_def(card);
        card_line(
            &mut out,
            battle,
            def,
            &format!("[S{slot}] {}", def.name),
            view,
        );
    }
    let _ = writeln!(
        out,
        "Deck: {} cards | Discard: {} cards",
        battle.deck_len(),
        battle.discard().len()
    );
    let list: Vec<String> = battle
        .deck_list()
        .into_iter()
        .map(|(id, n)| format!("{id} x{n}"))
        .collect();
    let _ = writeln!(out, "Deck list: {}", list.join(", "));
    out
}

/// `  {head} {summary}[ | keywords]`, then the script (AI) or `: text` (human).
fn card_line(out: &mut String, battle: &Battle, def: &CardDef, head: &str, view: View) {
    let library = battle.library();
    let _ = write!(out, "  {head} {}", kind_summary(library, def));
    if !def.keywords.is_empty() {
        let _ = write!(
            out,
            " | {}",
            keyword_list(library, &def.keywords).join(", ")
        );
    }
    match view {
        View::Ai => {
            let _ = writeln!(out);
            if let Some(source) = library.script_source(&format!("cards/{}", def.id)) {
                let _ = writeln!(out, "    script:");
                push_script(out, source, 6);
            }
        }
        View::Human => {
            let text = human_card_text(library, &def.id);
            if text.is_empty() {
                let _ = writeln!(out);
            } else {
                let _ = writeln!(out, ": {text}");
            }
        }
    }
}

/// The comment-stripped source, each non-blank line indented by `indent` spaces.
pub(crate) fn push_script(out: &mut String, source: &str, indent: usize) {
    for line in strip_comments(source)
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
    {
        let _ = writeln!(out, "{:indent$}{line}", "");
    }
}

fn render_side(out: &mut String, battle: &Battle, side: SideId, title: &str) {
    let _ = writeln!(out, "== {title} ==");
    let options = battle.attack_options();
    for (row, label) in [(Row::Front, "Front"), (Row::Back, "Back")] {
        let units: Vec<&Unit> = battle
            .units()
            .filter(|u| u.side == side && u.row == row)
            .collect();
        let _ = writeln!(out, "{label}:");
        if units.is_empty() {
            let _ = writeln!(out, "  (empty)");
        }
        for u in units {
            let _ = write!(
                out,
                "  [U{}] {} HP {}/{} ATK {}",
                u.id.0,
                u.name,
                u.hp,
                u.max_hp(),
                battle.attack(u.id)
            );
            let defense = battle.defense(u.id);
            if defense > 0 {
                let _ = write!(out, " DEF {defense}");
            }
            let statuses: Vec<_> = u
                .temporaries
                .iter()
                .filter_map(|t| {
                    if let Temporary::Status(s) = t {
                        Some(s)
                    } else {
                        None
                    }
                })
                .collect();
            let innate: Vec<KeywordRef> = battle
                .keywords(u.id)
                .into_iter()
                .filter(|k| !statuses.iter().any(|s| s.keyword == k.0))
                .collect();
            for k in keyword_list(battle.library(), &innate) {
                let _ = write!(out, " {k}");
            }
            if u.tapped {
                let _ = write!(out, " (tapped)");
            }
            if u.summoning_sick {
                let _ = write!(out, " (summoning sick)");
            }
            if !statuses.is_empty() {
                let list: Vec<String> = statuses
                    .iter()
                    .map(|s| {
                        let mut name =
                            keyword_name(battle.library(), &KeywordRef(s.keyword.clone(), s.param));
                        if let Some(turns) = s.turns {
                            let _ = write!(name, " ({turns} turns)");
                        }
                        name
                    })
                    .collect();
                let _ = write!(out, " | statuses: {}", list.join(", "));
            }
            if !u.equipment.is_empty() {
                let names: Vec<&str> = u
                    .equipment
                    .iter()
                    .map(|c| battle.card_def(*c).name.as_str())
                    .collect();
                let _ = write!(out, " | equipment: {}", names.join(", "));
            }
            if let Some(intent) = battle.intent(u.id) {
                let summary = match (intent, battle.intent_damage(u.id)) {
                    (_, Some(damage)) => format!("attack {damage}"),
                    (Intent::Ability { ability, target }, None) => {
                        let name = battle
                            .abilities(u.id)
                            .into_iter()
                            .find(|a| a.id == *ability)
                            .map_or(ability.clone(), |a| a.name);
                        match target {
                            Some(t) => format!("{name} on U{}", t.0),
                            None => name,
                        }
                    }
                    (intent, None) => intent_summary(intent),
                };
                let _ = write!(out, " | intent: {summary}");
            }
            if let Some((_, targets)) = options.iter().find(|(id, _)| *id == u.id) {
                let list: Vec<String> = targets.iter().map(|t| format!("U{}", t.0)).collect();
                let _ = write!(out, " | can attack: {}", list.join(", "));
            }
            let _ = writeln!(out);
        }
    }
}

/// An intent as listed data: `attack 6`, `token DEF +1 to self`, or the ability id.
pub(crate) fn intent_summary(intent: &Intent) -> String {
    match intent {
        Intent::Attack { damage } => format!("attack {damage}"),
        Intent::AddToken { token, to } => {
            let to = match to {
                IntentTarget::SelfUnit => "self",
                IntentTarget::AllAllies => "all allies",
            };
            format!("token {} to {to}", token_summary(token))
        }
        Intent::Ability { ability, target } => match target {
            Some(t) => format!("{ability} on U{}", t.0),
            None => ability.clone(),
        },
    }
}

fn token_summary(token: &Token) -> String {
    match token {
        Token::Attack(n) => format!("ATK {n:+}"),
        Token::Defense(n) => format!("DEF +{n}"),
    }
}

/// `Upkeep 1`: a keyword's name and parameter.
pub(crate) fn keyword_name(library: &CardLibrary, k: &KeywordRef) -> String {
    let name = library
        .keyword(&k.0)
        .map_or(k.0.as_str(), |d| d.name.as_str());
    match k.1 {
        Some(n) => format!("{name} {n}"),
        None => name.to_string(),
    }
}

/// Keyword names with parameters. The same keyword from two sources shows once, at its last.
pub(crate) fn keyword_list(library: &CardLibrary, keywords: &[KeywordRef]) -> Vec<String> {
    keywords
        .iter()
        .enumerate()
        .filter(|(i, k)| !keywords[i + 1..].iter().any(|later| later.0 == k.0))
        .map(|(_, k)| keyword_name(library, k))
        .collect()
}

pub(crate) fn target_name(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::None => "none",
        TargetKind::AllyUnit => "ally unit",
        TargetKind::EnemyUnit => "enemy unit",
        TargetKind::AnyUnit => "any unit",
        TargetKind::AllEnemies => "all enemies",
    }
}

/// `creature ATK a HP h`, `equipment ATK +a HP +h DEF +d`, or `{kind}, target {target}`.
pub(crate) fn kind_summary(library: &CardLibrary, def: &CardDef) -> String {
    let one_shot = |kind: &str| {
        format!(
            "{kind}, target {}",
            target_name(library.card_target(&def.id))
        )
    };
    match &def.kind {
        CardKind::Creature { attack, hp } => format!("creature ATK {attack} HP {hp}"),
        CardKind::Equipment {
            attack,
            hp,
            defense,
        } => {
            let mut parts = vec!["equipment".to_string()];
            if *attack != 0 {
                parts.push(format!("ATK {attack:+}"));
            }
            if *hp != 0 {
                parts.push(format!("HP {hp:+}"));
            }
            if *defense != 0 {
                parts.push(format!("DEF +{defense}"));
            }
            parts.join(" ")
        }
        CardKind::Consumable => one_shot("consumable"),
        CardKind::Alteration => one_shot("alteration"),
        CardKind::Phenomenon => one_shot("phenomenon"),
        CardKind::Skill => one_shot("skill"),
    }
}

/// A card's text for humans: `Ranged. Upkeep 1. {effect} {Ability}: {text} ...`.
pub fn human_card_text(library: &CardLibrary, card_id: &str) -> String {
    let Some(def) = library.card(card_id) else {
        return String::new();
    };
    let mut parts: Vec<String> = keyword_list(library, &def.keywords)
        .into_iter()
        .map(|k| format!("{k}."))
        .collect();
    parts.extend(def.text.effect.clone());
    parts.extend(
        def.text
            .abilities
            .values()
            .map(|a| format!("{}: {}", a.name, a.text)),
    );
    parts.retain(|p| !p.trim().is_empty());
    parts.join(" ")
}

/// A keyword's text for humans, with its parameter filled in (`{n}` → 2).
pub fn keyword_hover_text(
    library: &CardLibrary,
    keyword: &str,
    param: Option<i64>,
) -> Option<String> {
    let def = library.keyword(keyword)?;
    Some(match (&def.param, param) {
        (Some(name), Some(n)) => def.text.replace(&format!("{{{name}}}"), &n.to_string()),
        _ => def.text.clone(),
    })
}
