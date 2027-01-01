//! The card library: definitions from RON, behavior from Lua scripts.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use mlua::{Table, Value};

use crate::script::ScriptEngine;
use crate::{CardDef, CardKind, CardText, KeywordDef, KeywordRef, MonsterDef, TargetKind};

/// A target string from a script.
pub(crate) fn parse_target(s: &str) -> Option<TargetKind> {
    Some(match s {
        "none" => TargetKind::None,
        "ally_unit" => TargetKind::AllyUnit,
        "enemy_unit" => TargetKind::EnemyUnit,
        "any_unit" => TargetKind::AnyUnit,
        "all_enemies" => TargetKind::AllEnemies,
        _ => return None,
    })
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LoadError {
    #[error("failed to parse data: {0}")]
    Parse(String),
    #[error("duplicate id: {0}")]
    DuplicateId(String),
    #[error("monster has no intents and no next_intent: {0}")]
    EmptyIntents(String),
    #[error("{owner}: unknown keyword {keyword}")]
    UnknownKeyword { owner: String, keyword: String },
    #[error("{owner}: keyword {keyword} has the wrong parameter")]
    KeywordParam { owner: String, keyword: String },
    #[error("missing script: {0}")]
    MissingScript(String),
    #[error("script without a definition: {0}")]
    OrphanScript(String),
    #[error("script {script}: {message}")]
    Script { script: String, message: String },
    #[error("{owner}: ability {ability} needs both a script and a text")]
    AbilityText { owner: String, ability: String },
    /// A name carrying a control character: it would break the line it is rendered on.
    #[error("{owner}: {field} has a control character U+{codepoint:04X}")]
    BadName {
        owner: String,
        field: String,
        codepoint: u32,
    },
    /// Human text carrying a control character, for the same reason.
    #[error("{owner}: {field} has a control character U+{codepoint:04X}")]
    BadText {
        owner: String,
        field: String,
        codepoint: u32,
    },
}

/// The first control character of `s`, as a code point. Names and human text are rendered on
/// one line each, so a newline or tab in them would forge the line around it.
fn first_control(s: &str) -> Option<u32> {
    s.chars().find(|c| c.is_control()).map(|c| c as u32)
}

/// Checks a name: no control characters, and not empty once trimmed.
fn check_name(owner: &str, field: &str, name: &str) -> Result<(), LoadError> {
    if let Some(cp) = first_control(name) {
        return Err(LoadError::BadName {
            owner: owner.into(),
            field: field.into(),
            codepoint: cp,
        });
    }
    if name.trim().is_empty() {
        return Err(LoadError::BadName {
            owner: owner.into(),
            field: field.into(),
            codepoint: 0,
        });
    }
    Ok(())
}

/// Checks human text: every part on one line, no control characters.
fn check_text(owner: &str, text: &CardText) -> Result<(), LoadError> {
    let bad = |field: &str, s: &str| {
        first_control(s).map(|codepoint| LoadError::BadText {
            owner: owner.into(),
            field: field.into(),
            codepoint,
        })
    };
    if let Some(e) = bad("text.effect", text.effect.as_deref().unwrap_or("")) {
        return Err(e);
    }
    for (id, a) in &text.abilities {
        if let Some(e) = bad(&format!("text.abilities.{id}.name"), &a.name) {
            return Err(e);
        }
        if let Some(e) = bad(&format!("text.abilities.{id}.text"), &a.text) {
            return Err(e);
        }
    }
    Ok(())
}

/// The sources a library is built from. The engine reads no files: callers pass these in.
#[derive(Clone, Debug, Default)]
pub struct LibrarySources {
    pub cards: String,
    pub monsters: String,
    pub keywords: String,
    /// Lua sources keyed `"cards/<id>"`, `"monsters/<id>"` or `"keywords/<id>"`.
    pub scripts: BTreeMap<String, String>,
}

pub(crate) const QUERIES: [&str; 9] = [
    "can_attack",
    "can_reach",
    "can_activate",
    "can_be_targeted",
    "attack",
    "defense",
    "damage_dealt",
    "damage_taken",
    "upkeep",
];
pub(crate) const EVENTS: [&str; 8] = [
    "on_play",
    "on_enter",
    "on_leave",
    "on_turn_start",
    "on_turn_end",
    "on_attacked",
    "on_damaged",
    "on_death",
];
pub(crate) const TARGETS: [&str; 5] =
    ["none", "ally_unit", "enemy_unit", "any_unit", "all_enemies"];

/// An ability as its script declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedAbility {
    pub(crate) id: String,
    pub(crate) target: TargetKind,
    pub(crate) energy: u32,
}

/// Loaded scripts and the diagnostics their runtime errors leave.
struct Scripts {
    engine: ScriptEngine,
    tables: HashMap<String, Table>,
    /// Abilities by script key, ids ascending.
    abilities: HashMap<String, Vec<ParsedAbility>>,
    sources: BTreeMap<String, String>,
    diagnostics: Mutex<Vec<String>>,
}

/// All card, monster and keyword definitions available to battles.
#[derive(Clone)]
pub struct CardLibrary {
    cards: HashMap<String, CardDef>,
    monsters: HashMap<String, MonsterDef>,
    keywords: HashMap<String, KeywordDef>,
    scripts: Arc<Scripts>,
}

impl std::fmt::Debug for CardLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardLibrary")
            .field("cards", &self.cards.len())
            .field("monsters", &self.monsters.len())
            .field("keywords", &self.keywords.len())
            .field("scripts", &self.scripts.tables.len())
            .finish()
    }
}

/// Who owns a script, which decides the fields it may have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Keyword,
    Permanent,
    OneShot,
    Monster,
}

fn parse<T: serde::de::DeserializeOwned>(src: &str) -> Result<Vec<T>, LoadError> {
    ron::from_str(src).map_err(|e| LoadError::Parse(e.to_string()))
}

impl CardLibrary {
    /// Parses the definitions, loads and checks every script.
    pub fn load(sources: &LibrarySources) -> Result<CardLibrary, LoadError> {
        let mut cards = HashMap::new();
        for card in parse::<CardDef>(&sources.cards)? {
            check_name(&card.id, "name", &card.name)?;
            check_text(&card.id, &card.text)?;
            if cards.contains_key(&card.id) {
                return Err(LoadError::DuplicateId(card.id));
            }
            cards.insert(card.id.clone(), card);
        }
        let mut monsters = HashMap::new();
        for monster in parse::<MonsterDef>(&sources.monsters)? {
            check_name(&monster.id, "name", &monster.name)?;
            check_text(&monster.id, &monster.text)?;
            if monsters.contains_key(&monster.id) {
                return Err(LoadError::DuplicateId(monster.id));
            }
            monsters.insert(monster.id.clone(), monster);
        }
        let mut keywords = HashMap::new();
        for keyword in parse::<KeywordDef>(&sources.keywords)? {
            check_name(&keyword.id, "name", &keyword.name)?;
            if let Some(cp) = first_control(&keyword.text) {
                return Err(LoadError::BadText {
                    owner: keyword.id.clone(),
                    field: "text".into(),
                    codepoint: cp,
                });
            }
            if keywords.contains_key(&keyword.id) {
                return Err(LoadError::DuplicateId(keyword.id));
            }
            keywords.insert(keyword.id.clone(), keyword);
        }

        let check_keywords = |owner: &str, refs: &[KeywordRef]| -> Result<(), LoadError> {
            for KeywordRef(id, param) in refs {
                let def = keywords.get(id).ok_or_else(|| LoadError::UnknownKeyword {
                    owner: owner.into(),
                    keyword: id.clone(),
                })?;
                if def.param.is_some() != param.is_some() {
                    return Err(LoadError::KeywordParam {
                        owner: owner.into(),
                        keyword: id.clone(),
                    });
                }
            }
            Ok(())
        };
        let mut card_ids: Vec<&String> = cards.keys().collect();
        card_ids.sort();
        for id in &card_ids {
            check_keywords(id, &cards[*id].keywords)?;
        }
        let mut monster_ids: Vec<&String> = monsters.keys().collect();
        monster_ids.sort();
        for id in &monster_ids {
            check_keywords(id, &monsters[*id].keywords)?;
        }
        let mut keyword_ids: Vec<&String> = keywords.keys().collect();
        keyword_ids.sort();
        for id in &keyword_ids {
            let key = format!("keywords/{id}");
            if !sources.scripts.contains_key(&key) {
                return Err(LoadError::MissingScript(key));
            }
        }

        let engine = ScriptEngine::new();
        let mut tables = HashMap::new();
        let mut all_abilities = HashMap::new();
        for (key, src) in &sources.scripts {
            let (owner, text) = match key.split_once('/') {
                Some(("cards", id)) => match cards.get(id) {
                    Some(c) if c.kind.is_one_shot() => (Owner::OneShot, Some(&c.text)),
                    Some(c) => (Owner::Permanent, Some(&c.text)),
                    None => return Err(LoadError::OrphanScript(key.clone())),
                },
                Some(("monsters", id)) => match monsters.get(id) {
                    Some(m) => (Owner::Monster, Some(&m.text)),
                    None => return Err(LoadError::OrphanScript(key.clone())),
                },
                Some(("keywords", id)) if keywords.contains_key(id) => (Owner::Keyword, None),
                _ => return Err(LoadError::OrphanScript(key.clone())),
            };
            let script_err = |message: String| LoadError::Script {
                script: key.clone(),
                message,
            };
            let table = engine.load(key, src).map_err(script_err)?;
            let abilities = validate(&engine, owner, &table).map_err(script_err)?;
            if let Some(text) = text {
                let ids: Vec<String> = abilities.iter().map(|a| a.id.clone()).collect();
                check_ability_text(key, &ids, text)?;
            }
            tables.insert(key.clone(), table);
            all_abilities.insert(key.clone(), abilities);
        }
        // Owners without a script may not name abilities in their text.
        for (prefix, texts) in [
            (
                "cards",
                cards.values().map(|c| (&c.id, &c.text)).collect::<Vec<_>>(),
            ),
            (
                "monsters",
                monsters
                    .values()
                    .map(|m| (&m.id, &m.text))
                    .collect::<Vec<_>>(),
            ),
        ] {
            let mut texts = texts;
            texts.sort_by_key(|(id, _)| *id);
            for (id, text) in texts {
                let key = format!("{prefix}/{id}");
                if !tables.contains_key(&key) {
                    check_ability_text(&key, &[], text)?;
                }
            }
        }
        for id in &monster_ids {
            let has_next = tables
                .get(&format!("monsters/{id}"))
                .is_some_and(|t| matches!(t.get::<Value>("next_intent"), Ok(Value::Function(_))));
            if monsters[*id].intents.is_empty() && !has_next {
                return Err(LoadError::EmptyIntents((*id).clone()));
            }
        }
        let scripts = Scripts {
            engine,
            tables,
            abilities: all_abilities,
            sources: sources.scripts.clone(),
            diagnostics: Mutex::new(Vec::new()),
        };
        Ok(CardLibrary {
            cards,
            monsters,
            keywords,
            scripts: Arc::new(scripts),
        })
    }

    pub fn card(&self, id: &str) -> Option<&CardDef> {
        self.cards.get(id)
    }

    pub fn monster(&self, id: &str) -> Option<&MonsterDef> {
        self.monsters.get(id)
    }

    pub fn keyword(&self, id: &str) -> Option<&KeywordDef> {
        self.keywords.get(id)
    }

    /// Whom a one-shot card targets: its script's `target`, `None` without one.
    pub fn card_target(&self, card_id: &str) -> TargetKind {
        self.script(&format!("cards/{card_id}"))
            .and_then(|t| t.get::<Option<String>>("target").ok().flatten())
            .and_then(|s| parse_target(&s))
            .unwrap_or(TargetKind::None)
    }

    /// The raw Lua source of a script, comments included.
    pub fn script_source(&self, key: &str) -> Option<&str> {
        self.scripts.sources.get(key).map(String::as_str)
    }

    /// Runtime script errors seen so far, without duplicates, at most 100.
    pub fn diagnostics(&self) -> Vec<String> {
        self.scripts
            .diagnostics
            .lock()
            .expect("diagnostics lock")
            .clone()
    }

    pub(crate) fn report(&self, message: String) {
        let mut d = self.scripts.diagnostics.lock().expect("diagnostics lock");
        if d.len() < 100 && !d.contains(&message) {
            d.push(message);
        }
    }

    pub(crate) fn script(&self, key: &str) -> Option<&Table> {
        self.scripts.tables.get(key)
    }

    /// The abilities a script declares, ids ascending.
    pub(crate) fn abilities(&self, key: &str) -> &[ParsedAbility] {
        self.scripts.abilities.get(key).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn engine(&self) -> &ScriptEngine {
        &self.scripts.engine
    }
}

impl CardKind {
    /// Consumables, alterations, phenomena and skills: cards whose script is `on_play`.
    pub fn is_one_shot(&self) -> bool {
        !matches!(self, CardKind::Creature { .. } | CardKind::Equipment { .. })
    }
}

fn check_ability_text(key: &str, abilities: &[String], text: &CardText) -> Result<(), LoadError> {
    let owner = key.split_once('/').map_or(key, |(_, id)| id);
    for a in abilities {
        if !text.abilities.contains_key(a) {
            return Err(LoadError::AbilityText {
                owner: owner.into(),
                ability: a.clone(),
            });
        }
    }
    for a in text.abilities.keys() {
        if !abilities.contains(a) {
            return Err(LoadError::AbilityText {
                owner: owner.into(),
                ability: a.clone(),
            });
        }
    }
    Ok(())
}

fn expect_function(name: &str, v: &Value) -> Result<(), String> {
    match v {
        Value::Function(_) => Ok(()),
        other => Err(format!(
            "{name} must be a function, not a {}",
            other.type_name()
        )),
    }
}

fn expect_target(name: &str, v: &Value) -> Result<(), String> {
    match v {
        Value::String(s) if TARGETS.contains(&s.to_string_lossy().as_str()) => Ok(()),
        _ => Err(format!("{name} must be one of {}", TARGETS.join(", "))),
    }
}

/// Checks a script table's shape for its owner; returns its abilities, ids ascending.
fn validate(
    engine: &ScriptEngine,
    owner: Owner,
    table: &Table,
) -> Result<Vec<ParsedAbility>, String> {
    let mut abilities = Vec::new();
    for (name, value) in engine.fields(table)? {
        let n = name.as_str();
        let hook = QUERIES.contains(&n) || (EVENTS.contains(&n) && n != "on_play");
        match (owner, n) {
            (Owner::OneShot, "on_play" | "filter") => expect_function(n, &value)?,
            (Owner::OneShot, "target") => expect_target(n, &value)?,
            (Owner::Keyword | Owner::Permanent | Owner::Monster, _) if hook => {
                expect_function(n, &value)?
            }
            (Owner::Permanent | Owner::Monster, "abilities") => {
                let Value::Table(t) = &value else {
                    return Err("abilities must be a table".into());
                };
                for (id, ability) in engine.fields(t).map_err(|e| format!("abilities: {e}"))? {
                    abilities.push(validate_ability(engine, &id, &ability)?);
                }
            }
            (Owner::Monster, "next_intent") => expect_function(n, &value)?,
            _ => return Err(format!("unknown or disallowed field '{n}'")),
        }
    }
    Ok(abilities)
}

fn validate_ability(
    engine: &ScriptEngine,
    id: &str,
    ability: &Value,
) -> Result<ParsedAbility, String> {
    let Value::Table(t) = ability else {
        return Err(format!("ability {id} must be a table"));
    };
    let mut has_run = false;
    let mut parsed = ParsedAbility {
        id: id.to_string(),
        target: TargetKind::None,
        energy: 0,
    };
    for (name, value) in engine.fields(t).map_err(|e| format!("ability {id}: {e}"))? {
        match name.as_str() {
            "run" => {
                expect_function("run", &value).map_err(|e| format!("ability {id}: {e}"))?;
                has_run = true;
            }
            "filter" => {
                expect_function("filter", &value).map_err(|e| format!("ability {id}: {e}"))?
            }
            "target" => {
                expect_target("target", &value).map_err(|e| format!("ability {id}: {e}"))?;
                if let Value::String(s) = &value {
                    parsed.target = parse_target(&s.to_string_lossy()).expect("checked");
                }
            }
            "cost" => {
                let Value::Table(cost) = &value else {
                    return Err(format!("ability {id}: cost must be a table"));
                };
                for (k, v) in engine
                    .fields(cost)
                    .map_err(|e| format!("ability {id}: cost: {e}"))?
                {
                    match (k.as_str(), v) {
                        ("energy", Value::Integer(n)) if (0..=u32::MAX as i64).contains(&n) => {
                            parsed.energy = n as u32
                        }
                        _ => {
                            return Err(format!(
                                "ability {id}: cost allows only energy = <integer >= 0>"
                            ));
                        }
                    }
                }
            }
            other => return Err(format!("ability {id}: unknown field '{other}'")),
        }
    }
    if has_run {
        Ok(parsed)
    } else {
        Err(format!("ability {id} needs a run function"))
    }
}
