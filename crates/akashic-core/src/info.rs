//! Card and keyword details for an AI's lookup tools: data and comment-stripped scripts,
//! never human text.

use std::fmt::Write;

use crate::text::{intent_summary, keyword_list, kind_summary, push_script, target_name};
use crate::{Battle, CardDef, CardInstanceId, CardLibrary, KeywordRef, Row, UnitId, UnitSource};

/// Details of a unit (`U3`), a visible card (`C2`: in hand, discarded or equipped), a stock
/// slot (`S0`), a card id or a monster id.
pub fn card_info(battle: &Battle, x: &str) -> Result<String, String> {
    let unknown = || format!("no unit, card or card id '{x}'");
    let library = battle.library();
    let number = |prefix: char| x.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
    let mut out = String::new();
    if let Some(n) = number('U') {
        let u = battle.unit(UnitId(n)).ok_or_else(unknown)?;
        let row = match u.row {
            Row::Front => "front",
            Row::Back => "back",
        };
        let _ = writeln!(
            out,
            "Unit U{n}: {}, {row} row, HP {}/{}, ATK {}",
            u.name,
            u.hp,
            u.max_hp(),
            battle.attack(u.id)
        );
        match &u.source {
            UnitSource::Creature(card) => card_section(&mut out, library, battle.card_def(*card)),
            UnitSource::Monster(id) => monster_section(&mut out, library, id),
            UnitSource::Player => {}
        }
        for &card in &u.equipment {
            let def = battle.card_def(card);
            let _ = writeln!(out, "Equipment: {}", def.name);
            card_section(&mut out, library, def);
        }
    } else if let Some(n) = number('C') {
        let card = CardInstanceId(n);
        let visible = battle.hand().contains(&card)
            || battle.discard().contains(&card)
            || battle.units().any(|u| u.equipment.contains(&card));
        if !visible {
            return Err(unknown());
        }
        card_section(&mut out, library, battle.card_def(card));
    } else if let Some(n) = number('S') {
        let card = *battle.stock().get(n as usize).ok_or_else(unknown)?;
        card_section(&mut out, library, battle.card_def(card));
    } else if let Some(def) = library.card(x) {
        card_section(&mut out, library, def);
    } else if library.monster(x).is_some() {
        monster_section(&mut out, library, x);
    } else {
        return Err(unknown());
    }
    Ok(out)
}

/// A keyword's id, name, parameter and comment-stripped script.
pub fn keyword_info(library: &CardLibrary, keyword: &str) -> Result<String, String> {
    let def = library
        .keyword(keyword)
        .ok_or_else(|| format!("no keyword '{keyword}'"))?;
    let mut out = String::new();
    let _ = writeln!(out, "Keyword: {} ({})", def.name, def.id);
    let _ = writeln!(out, "Parameter: {}", def.param.as_deref().unwrap_or("none"));
    script_section(&mut out, library, &format!("keywords/{}", def.id));
    Ok(out)
}

fn card_section(out: &mut String, library: &CardLibrary, def: &CardDef) {
    let _ = writeln!(out, "Card: {} ({})", def.name, def.id);
    let _ = writeln!(out, "Kind: {}", kind_summary(library, def));
    let _ = writeln!(out, "Cost: {}", def.cost);
    keywords_line(out, library, &def.keywords);
    let names = |id: &str| def.text.abilities.get(id).map(|a| a.name.clone());
    abilities_line(out, library, &format!("cards/{}", def.id), names);
    script_section(out, library, &format!("cards/{}", def.id));
}

fn monster_section(out: &mut String, library: &CardLibrary, id: &str) {
    let Some(def) = library.monster(id) else {
        return;
    };
    let key = format!("monsters/{id}");
    let _ = writeln!(out, "Monster: {} ({})", def.name, def.id);
    keywords_line(out, library, &def.keywords);
    abilities_line(out, library, &key, |a: &str| {
        def.text.abilities.get(a).map(|t| t.name.clone())
    });
    let scripted = library
        .script(&key)
        .is_some_and(|t| t.contains_key("next_intent").unwrap_or(false));
    if scripted {
        let _ = writeln!(out, "Intents: chosen by script");
    } else {
        let list: Vec<String> = def.intents.iter().map(intent_summary).collect();
        let _ = writeln!(out, "Intents: {}", list.join(", "));
    }
    script_section(out, library, &key);
}

fn keywords_line(out: &mut String, library: &CardLibrary, keywords: &[KeywordRef]) {
    let list = keyword_list(library, keywords);
    let _ = writeln!(
        out,
        "Keywords: {}",
        if list.is_empty() {
            "none".to_string()
        } else {
            list.join(", ")
        }
    );
}

fn abilities_line(
    out: &mut String,
    library: &CardLibrary,
    key: &str,
    name: impl Fn(&str) -> Option<String>,
) {
    let list: Vec<String> = library
        .abilities(key)
        .iter()
        .map(|a| {
            let energy = if a.energy > 0 {
                format!(" + {} energy", a.energy)
            } else {
                String::new()
            };
            let name = name(&a.id).unwrap_or_else(|| a.id.clone());
            format!(
                "{} \"{name}\" (target {}, cost: tap{energy})",
                a.id,
                target_name(a.target)
            )
        })
        .collect();
    let _ = writeln!(
        out,
        "Abilities: {}",
        if list.is_empty() {
            "none".to_string()
        } else {
            list.join("; ")
        }
    );
}

fn script_section(out: &mut String, library: &CardLibrary, key: &str) {
    match library.script_source(key) {
        Some(source) => {
            let _ = writeln!(out, "Script:");
            push_script(out, source, 2);
        }
        None => {
            let _ = writeln!(out, "Script: none");
        }
    }
}
