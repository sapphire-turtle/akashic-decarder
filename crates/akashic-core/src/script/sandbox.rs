//! The script environment: whitelisted globals, deterministic `pairs` and `tostring`, and
//! in-place freezing of everything a script keeps after loading.

use std::collections::HashSet;
use std::sync::Mutex;

use mlua::{Function, Lua, Table, Value};

const BASE: [&str; 6] = ["assert", "error", "ipairs", "select", "tonumber", "type"];
const STRING: [&str; 8] = [
    "byte", "char", "len", "lower", "rep", "reverse", "sub", "upper",
];
const TABLE: [&str; 7] = [
    "concat", "insert", "move", "pack", "remove", "sort", "unpack",
];
const MATH: [&str; 11] = [
    "abs",
    "ceil",
    "floor",
    "fmod",
    "max",
    "min",
    "tointeger",
    "type",
    "ult",
    "maxinteger",
    "mininteger",
];

/// Builds the globals every script environment starts from. Library tables are frozen.
/// `getmetatable` is the private `debug.getmetatable`, used to reach the string metatable.
pub(super) fn build_globals(
    lua: &Lua,
    getmetatable: &Function,
    getupvalue: &Function,
) -> mlua::Result<Table> {
    let g = lua.globals();
    let globals = lua.create_table()?;
    for name in BASE {
        globals.raw_set(name, g.raw_get::<Value>(name)?)?;
    }
    for (lib, names) in [
        ("string", &STRING[..]),
        ("table", &TABLE[..]),
        ("math", &MATH[..]),
    ] {
        let src: Table = g.raw_get(lib)?;
        let t = lua.create_table()?;
        for &name in names {
            t.raw_set(name, src.raw_get::<Value>(name)?)?;
        }
        globals.raw_set(lib, t)?;
    }
    let utf8 = lua.create_table()?;
    for pair in g.raw_get::<Table>("utf8")?.pairs::<Value, Value>() {
        let (k, v) = pair?;
        utf8.raw_set(k, v)?;
    }
    globals.raw_set("utf8", utf8)?;
    globals.raw_set("pairs", lua.create_function(sorted_pairs)?)?;
    // `error` and `assert` with a table or function value would print its address in the
    // message; such values become "<table>" and the like.
    let guard: Table = lua
        .load(
            r#"local raw_error, type = ...
            local function plain(v)
                local t = type(v)
                if t == "string" or t == "number" or t == "nil" or t == "boolean" then return v end
                return "<" .. t .. ">"
            end
            local function error(v, level)
                if type(v) ~= "string" then return raw_error(plain(v), 0) end
                if level == 0 then return raw_error(v, 0) end
                return raw_error(v, (level or 1) + 1)
            end
            local function assert(v, message, ...)
                if v then return v, message, ... end
                if message == nil then message = "assertion failed!" end
                return raw_error(plain(message), 0)
            end
            return { error = error, assert = assert }"#,
        )
        .set_name("=sandbox")
        .call((
            g.raw_get::<Function>("error")?,
            g.raw_get::<Function>("type")?,
        ))?;
    globals.raw_set("error", guard.raw_get::<Function>("error")?)?;
    globals.raw_set("assert", guard.raw_get::<Function>("assert")?)?;
    let tostring: Function = g.raw_get("tostring")?;
    globals.raw_set(
        "tostring",
        lua.create_function(move |_, v: Value| match v {
            Value::Nil
            | Value::Boolean(_)
            | Value::Integer(_)
            | Value::Number(_)
            | Value::String(_) => tostring.call::<Value>(v),
            other => Err(mlua::Error::runtime(format!(
                "tostring: only nil, booleans, numbers and strings, not a {}",
                other.type_name()
            ))),
        })?,
    )?;
    // String methods (`("x"):upper()`) go through the string metatable: point it at the
    // sandbox `string` table so `string.format`, `string.dump` and the patterns are unreachable.
    let string_meta: Table = getmetatable.call("")?;
    string_meta.raw_set("__index", globals.raw_get::<Table>("string")?)?;
    for lib in ["string", "table", "math", "utf8"] {
        freeze(lua, getupvalue, &Value::Table(globals.raw_get(lib)?))?;
    }
    Ok(globals)
}

/// `pairs` in a fixed order: integer keys ascending, then string keys by bytes. Other key
/// types are an error, because their order would depend on addresses.
fn sorted_pairs(lua: &Lua, t: Table) -> mlua::Result<(Function, Value, Value)> {
    let target = frozen_store(&t).unwrap_or(t);
    let mut ints = Vec::new();
    let mut strings = Vec::new();
    for pair in target.pairs::<Value, Value>() {
        let (k, _) = pair?;
        match k {
            Value::Integer(i) => ints.push(i),
            Value::String(s) => strings.push(s.as_bytes().to_vec()),
            other => {
                return Err(mlua::Error::runtime(format!(
                    "pairs: table keys must be integers or strings, not a {}",
                    other.type_name()
                )));
            }
        }
    }
    ints.sort_unstable();
    strings.sort_unstable();
    let mut keys: Vec<Value> = ints.into_iter().map(Value::Integer).collect();
    for s in strings {
        keys.push(Value::String(lua.create_string(s)?));
    }
    let next = Mutex::new(0usize);
    let iter = lua.create_function(move |_, ()| {
        let mut i = next.lock().expect("pairs iterator lock");
        while let Some(k) = keys.get(*i) {
            *i += 1;
            let v: Value = target.raw_get(k.clone())?;
            if !v.is_nil() {
                return Ok((k.clone(), v));
            }
        }
        Ok((Value::Nil, Value::Nil))
    })?;
    Ok((iter, Value::Nil, Value::Nil))
}

/// The hidden store of a frozen table.
pub(super) fn frozen_store(t: &Table) -> Option<Table> {
    t.metatable()?
        .raw_get::<Option<Table>>("__frozen")
        .ok()
        .flatten()
}

/// Freezes, in place, every table reachable from `root`: through keys, values, and the
/// upvalues of Lua functions. References to the tables stay valid; writes raise an error.
pub(super) fn freeze(lua: &Lua, getupvalue: &Function, root: &Value) -> mlua::Result<()> {
    let newindex = lua.create_function(|_, ()| -> mlua::Result<()> {
        Err(mlua::Error::runtime("attempt to modify a frozen table"))
    })?;
    let len = lua.create_function(|_, t: Table| match frozen_store(&t) {
        Some(store) => Ok(store.raw_len()),
        None => Ok(t.raw_len()),
    })?;
    let mut visited = HashSet::new();
    let mut stack = vec![root.clone()];
    while let Some(v) = stack.pop() {
        match v {
            Value::Table(t) => {
                if !visited.insert(t.to_pointer() as usize) {
                    continue;
                }
                if frozen_store(&t).is_some() {
                    // Already frozen (a shared library table, say); its contents were walked then.
                    continue;
                }
                let store = lua.create_table()?;
                for pair in t.pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    stack.push(k.clone());
                    stack.push(v.clone());
                    store.raw_set(k, v)?;
                }
                t.clear()?;
                let meta = lua.create_table()?;
                meta.raw_set("__index", store.clone())?;
                meta.raw_set("__newindex", newindex.clone())?;
                meta.raw_set("__len", len.clone())?;
                meta.raw_set("__frozen", store)?;
                t.set_metatable(Some(meta))?;
            }
            Value::Function(f) => {
                if !visited.insert(f.to_pointer() as usize) || f.info().what == "C" {
                    continue;
                }
                for i in 1.. {
                    let (name, value): (Option<String>, Value) = getupvalue.call((f.clone(), i))?;
                    if name.is_none() {
                        break;
                    }
                    stack.push(value);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
