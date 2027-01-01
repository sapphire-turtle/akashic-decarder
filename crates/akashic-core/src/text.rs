//! A compact, line-oriented view of a battle for LLMs and the text CLI.
//! Built only from structured data; flavor text is never shown.

use std::fmt::Write;

use crate::{
    Battle, CardKind, ENEMY_SIDE, Effect, Intent, IntentTarget, Keyword, PLAYER_SIDE, Phase, Row,
    SideId, TargetKind, Token, Unit, UnitSource,
};

pub fn render_text(battle: &Battle) -> String {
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
        let _ = writeln!(
            out,
            "  [C{}] {} (cost {}): {}",
            card.0,
            def.name,
            def.cost,
            card_summary(&def.kind)
        );
    }
    let _ = writeln!(
        out,
        "Stock ({}/{}):",
        battle.stock().len(),
        battle.config().stock_slots
    );
    for (slot, &card) in battle.stock().iter().enumerate() {
        let def = battle.card_def(card);
        let _ = writeln!(out, "  [S{slot}] {}: {}", def.name, card_summary(&def.kind));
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
            let _ = write!(out, "  [U{}] {} HP {}/{}", u.id.0, u.name, u.hp, u.max_hp());
            // A monster's own attack only matters for Counter; its attacks come from intents.
            let monster = matches!(u.source, UnitSource::Monster(_));
            if !monster {
                let _ = write!(out, " ATK {}", u.attack());
            } else if u.has_keyword(Keyword::Counter) {
                let _ = write!(out, " counter ATK {}", u.attack());
            }
            if u.defense() > 0 {
                let _ = write!(out, " DEF {}", u.defense());
            }
            for k in [Keyword::Ranged, Keyword::Counter] {
                if u.has_keyword(k) {
                    let _ = write!(out, " {k:?}");
                }
            }
            if u.summoning_sick {
                let _ = write!(out, " (summoning sick)");
            }
            if let Some(intent) = battle.intent(u.id) {
                let summary = match battle.intent_damage(u.id) {
                    Some(damage) => format!("attack {damage}"),
                    None => intent_summary(intent),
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

fn intent_summary(intent: &Intent) -> String {
    match intent {
        Intent::Attack { damage } => format!("attack {damage}"),
        Intent::AddToken { token, to } => {
            let to = match to {
                IntentTarget::SelfUnit => "self",
                IntentTarget::AllAllies => "all allies",
            };
            format!("{} to {to}", token_summary(token))
        }
    }
}

fn token_summary(token: &Token) -> String {
    match token {
        Token::Attack(n) => format!("ATK {n:+}"),
        Token::Defense(n) => format!("DEF +{n}"),
    }
}

fn keywords_summary(keywords: &[Keyword]) -> String {
    keywords.iter().map(|k| format!(" {k:?}")).collect()
}

fn card_summary(kind: &CardKind) -> String {
    match kind {
        CardKind::Creature {
            attack,
            hp,
            keywords,
            upkeep,
        } => {
            let mut s = format!(
                "creature ATK {attack} HP {hp}{}",
                keywords_summary(keywords)
            );
            if *upkeep > 0 {
                let _ = write!(s, " upkeep {upkeep}");
            }
            s
        }
        CardKind::Equipment {
            attack,
            hp,
            defense,
            keywords,
        } => {
            let mut parts = Vec::new();
            if *attack != 0 {
                parts.push(format!("ATK {attack:+}"));
            }
            if *hp != 0 {
                parts.push(format!("HP {hp:+}"));
            }
            if *defense != 0 {
                parts.push(format!("DEF +{defense}"));
            }
            format!(
                "equipment (ally) {}{}",
                parts.join(" "),
                keywords_summary(keywords)
            )
        }
        CardKind::Consumable { target, effects } => effects_summary("consumable", *target, effects),
        CardKind::Alteration { target, effects } => effects_summary("alteration", *target, effects),
        CardKind::Phenomenon { target, effects } => effects_summary("phenomenon", *target, effects),
        CardKind::Skill { target, effects } => effects_summary("skill", *target, effects),
    }
}

fn effects_summary(kind: &str, target: TargetKind, effects: &[Effect]) -> String {
    let target = match target {
        TargetKind::None => "you",
        TargetKind::AllyUnit => "ally unit",
        TargetKind::EnemyUnit => "enemy unit",
        TargetKind::AnyUnit => "any unit",
        TargetKind::AllEnemies => "all enemies",
    };
    let effects: Vec<String> = effects
        .iter()
        .map(|e| match e {
            Effect::Damage(n) => format!("damage {n}"),
            Effect::Heal(n) => format!("heal {n}"),
            Effect::HealPlayer(n) => format!("heal you {n}"),
            Effect::AddToken(t) => token_summary(t),
            Effect::Draw(n) => format!("draw {n}"),
            Effect::GainEnergy(n) => format!("gain {n} energy"),
        })
        .collect();
    format!("{kind}, target {target}: {}", effects.join(", "))
}
