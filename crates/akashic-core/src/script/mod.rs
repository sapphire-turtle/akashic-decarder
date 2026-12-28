//! Sandboxed Lua 5.4 scripts for cards, keywords and monsters.
//!
//! One `ScriptEngine` (one Lua state) belongs to each card library. Scripts run in a whitelisted
//! environment, everything they keep after loading is frozen, and every call has an
//! instruction budget, so a script cannot hang the game or keep hidden state.

mod bytecode;
mod sandbox;
mod strip;

pub use strip::strip_comments;

use std::cell::Cell;

use mlua::{
    FromLuaMulti, Function, HookTriggers, IntoLuaMulti, Lua, LuaOptions, MultiValue, StdLib, Table,
    UserData, Value, VmState,
};

/// Lua instructions allowed per outermost hook call.
pub(crate) const INSTRUCTION_BUDGET: u32 = 100_000;
/// Memory allowed for the whole Lua state of one library.
pub(crate) const MEMORY_LIMIT: usize = 32 * 1024 * 1024;

/// Why a script call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallError {
    /// The script raised an error, broke a rule, or ran out of budget.
    Script(String),
    /// The Lua state ran out of memory. The battle cannot go on safely.
    Fault(String),
}

thread_local! {
    /// Budget ticks (of 1 000 instructions) used by the current outermost call.
    static TICKS: Cell<u32> = const { Cell::new(0) };
    /// How many budgeted calls are running on this thread.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

const TICK: u32 = 1_000;

/// Marks a budgeted call; the outermost one resets the budget.
struct BudgetGuard;

impl BudgetGuard {
    fn enter(lua: &Lua) -> BudgetGuard {
        DEPTH.with(|d| {
            if d.get() == 0 {
                TICKS.with(|t| t.set(0));
                // Reinstalling the hook also restarts Lua's own instruction count, so no call
                // inherits progress toward a tick from earlier calls: the budget is the same
                // whatever ran before.
                install_budget_hook(lua);
            }
            d.set(d.get() + 1);
        });
        BudgetGuard
    }
}

fn install_budget_hook(lua: &Lua) {
    lua.set_hook(HookTriggers::new().every_nth_instruction(TICK), |_, _| {
        let ticks = TICKS.with(|t| {
            t.set(t.get() + 1);
            t.get()
        });
        if ticks > INSTRUCTION_BUDGET / TICK {
            Err(mlua::Error::runtime("instruction budget exceeded"))
        } else {
            Ok(VmState::Continue)
        }
    })
    .expect("the instruction hook installs");
}

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get() - 1));
    }
}

/// The Lua state of one card library.
pub(crate) struct ScriptEngine {
    lua: Lua,
    /// The private `debug.getupvalue`, used only to freeze what scripts keep.
    getupvalue: Function,
    /// The globals every script environment starts from.
    globals: Table,
}

impl std::fmt::Debug for ScriptEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScriptEngine")
    }
}

impl Default for ScriptEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptEngine {
    pub(crate) fn new() -> ScriptEngine {
        // SAFETY: `debug` is the only unsafe library loaded. Its functions are captured here,
        // the global is removed, and it is never put in a script environment.
        let lua = unsafe {
            Lua::unsafe_new_with(
                StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::DEBUG,
                LuaOptions::new(),
            )
        };
        let setup = || -> mlua::Result<(Function, Table)> {
            let debug: Table = lua.globals().raw_get("debug")?;
            let getupvalue: Function = debug.raw_get("getupvalue")?;
            let getmetatable: Function = debug.raw_get("getmetatable")?;
            lua.globals().raw_set("debug", Value::Nil)?;
            let globals = sandbox::build_globals(&lua, &getmetatable, &getupvalue)?;
            Ok((getupvalue, globals))
        };
        let (getupvalue, globals) = setup().expect("the script sandbox builds");
        install_budget_hook(&lua);
        lua.set_memory_limit(MEMORY_LIMIT)
            .expect("the memory limit applies");
        ScriptEngine {
            lua,
            getupvalue,
            globals,
        }
    }

    /// Compile, static-check, run in a fresh env under budget, require a table, deep-freeze.
    pub(crate) fn load(&self, name: &str, source: &str) -> Result<Table, String> {
        let env = self.lua.create_table().map_err(|e| e.to_string())?;
        for pair in self.globals.pairs::<Value, Value>() {
            let (k, v) = pair.map_err(|e| e.to_string())?;
            env.raw_set(k, v).map_err(|e| e.to_string())?;
        }
        let chunk = self
            .lua
            .load(source)
            .set_name(name)
            .set_environment(env.clone())
            .into_function()
            .map_err(|e| e.to_string())?;
        bytecode::check_no_outer_state(&chunk.dump(false)).map_err(|e| format!("{name}: {e}"))?;
        let value: Value = self.call(&chunk, ()).map_err(|e| match e {
            CallError::Script(m) | CallError::Fault(m) => m,
        })?;
        let Value::Table(table) = value else {
            return Err(format!("{name}: a script must return a table"));
        };
        sandbox::freeze(&self.lua, &self.getupvalue, &Value::Table(env))
            .map_err(|e| e.to_string())?;
        sandbox::freeze(&self.lua, &self.getupvalue, &Value::Table(table.clone()))
            .map_err(|e| e.to_string())?;
        Ok(table)
    }

    /// Budgeted call. The budget resets only at the outermost call on this thread.
    pub(crate) fn call<A: IntoLuaMulti, R: FromLuaMulti>(
        &self,
        f: &Function,
        args: A,
    ) -> Result<R, CallError> {
        let _guard = BudgetGuard::enter(&self.lua);
        f.call(args).map_err(classify)
    }

    /// Same as `call`, with `ctx` created in a scope and passed as the first argument.
    #[allow(dead_code)] // Battle hooks use it from a later commit on.
    pub(crate) fn call_with<T: UserData, A: IntoLuaMulti, R: FromLuaMulti>(
        &self,
        f: &Function,
        ctx: T,
        args: A,
    ) -> Result<R, CallError> {
        let _guard = BudgetGuard::enter(&self.lua);
        self.lua
            .scope(|scope| {
                let ctx = scope.create_userdata(ctx)?;
                let mut all = vec![Value::UserData(ctx)];
                all.extend(args.into_lua_multi(&self.lua)?);
                f.call::<R>(MultiValue::from_vec(all))
            })
            .map_err(classify)
    }

    /// The string-keyed fields of a (frozen) script table, sorted by key. Other keys are an error.
    pub(crate) fn fields(&self, t: &Table) -> Result<Vec<(String, Value)>, String> {
        let store = sandbox::frozen_store(t).unwrap_or_else(|| t.clone());
        let mut out = Vec::new();
        for pair in store.pairs::<Value, Value>() {
            let (k, v) = pair.map_err(|e| e.to_string())?;
            match k {
                Value::String(s) => out.push((s.to_string_lossy(), v)),
                other => return Err(format!("unexpected {} key", other.type_name())),
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// The Lua state, for building argument values.
    #[allow(dead_code)] // Battle hooks use it from a later commit on.
    pub(crate) fn lua(&self) -> &Lua {
        &self.lua
    }
}

/// Memory errors are faults; every other error is the script's.
fn classify(e: mlua::Error) -> CallError {
    fn is_memory(e: &mlua::Error) -> bool {
        match e {
            mlua::Error::MemoryError(_) => true,
            mlua::Error::CallbackError { cause, .. } => is_memory(cause),
            mlua::Error::WithContext { cause, .. } => is_memory(cause),
            _ => false,
        }
    }
    // Keep the message, not Lua's stack traceback.
    let text = e.to_string();
    let message = text
        .split("\nstack traceback:")
        .next()
        .unwrap_or(&text)
        .to_string();
    if is_memory(&e) {
        CallError::Fault(message)
    } else {
        CallError::Script(message)
    }
}

#[cfg(test)]
mod tests {
    use super::{CallError, ScriptEngine};
    use mlua::{Table, Value};

    fn call_f(src: &str) -> Result<Value, CallError> {
        let e = ScriptEngine::new();
        let t = e.load("test", src).expect("loads");
        let f = t.get("f").expect("has f");
        e.call(&f, ())
    }

    fn call_string(src: &str) -> String {
        let e = ScriptEngine::new();
        let t = e.load("test", src).expect("loads");
        let f = t.get("f").expect("has f");
        e.call(&f, ()).expect("runs")
    }

    fn script_err(r: Result<Value, CallError>) -> String {
        match r {
            Err(CallError::Script(m)) => m,
            other => panic!("expected a script error, got {other:?}"),
        }
    }

    #[test]
    fn sandbox_hides_unsafe_globals() {
        let e = ScriptEngine::new();
        let names = [
            "io",
            "os",
            "package",
            "debug",
            "coroutine",
            "require",
            "load",
            "loadfile",
            "dofile",
            "collectgarbage",
            "print",
            "next",
            "rawset",
            "rawget",
            "rawequal",
            "rawlen",
            "setmetatable",
            "getmetatable",
            "pcall",
            "xpcall",
            "string.dump",
            "string.format",
            "string.find",
            "string.gsub",
            "string.gmatch",
            "string.match",
            "math.random",
            "math.randomseed",
            "math.sin",
            "math.sqrt",
            "math.pi",
            "math.huge",
            "(\"\").dump",
        ];
        for expr in names {
            let t: Table = e
                .load("test", &format!("return {{ v = {expr} }}"))
                .expect(expr);
            assert!(t.get::<Value>("v").unwrap().is_nil(), "{expr} is reachable");
        }
    }

    #[test]
    fn tostring_refuses_tables() {
        assert!(
            script_err(call_f("return { f = function() return tostring({}) end }"))
                .contains("tostring")
        );
    }

    #[test]
    fn pairs_visits_keys_in_fixed_order() {
        let src = r#"return { f = function()
            local t = {} t.b = 1 t[3] = 1 t.a = 1 t[1] = 1 t[2] = 1
            local out = {}
            for k in pairs(t) do out[#out + 1] = tostring(k) end
            return table.concat(out, ",")
        end }"#;
        assert_eq!(call_string(src), "1,2,3,a,b");
    }

    #[test]
    fn pairs_rejects_other_key_types() {
        script_err(call_f(
            "return { f = function() local t = {} t[1.5] = 1 for k in pairs(t) do end end }",
        ));
        script_err(call_f(
            "return { f = function() local t = {} t[{}] = 1 for k in pairs(t) do end end }",
        ));
    }

    #[test]
    fn returned_tables_are_frozen() {
        let src = "local M = {x = {1}} function M.f() M.x[1] = 2 end return M";
        assert!(script_err(call_f(src)).contains("frozen"));
    }

    #[test]
    fn table_insert_on_frozen_table_fails() {
        script_err(call_f(
            "local T = {1} return { f = function() table.insert(T, 2) end }",
        ));
    }

    #[test]
    fn library_tables_are_frozen() {
        script_err(call_f("return { f = function() string.upper = nil end }"));
        script_err(call_f("return { f = function() math.x = 1 end }"));
    }

    #[test]
    fn frozen_tables_read_normally() {
        let src = r#"local T = {10, 20, 30}
            return { f = function()
                local s = 0
                for _, v in ipairs(T) do s = s + v end
                return s + #T + T[2]
            end }"#;
        assert_eq!(call_f(src).unwrap(), Value::Integer(83));
    }

    #[test]
    fn frozen_tables_iterate_with_pairs() {
        let src = r#"local T = {x = 1, y = 2}
            return { f = function()
                local s = 0
                for _, v in pairs(T) do s = s + v end
                return s
            end }"#;
        assert_eq!(call_f(src).unwrap(), Value::Integer(3));
    }

    #[test]
    fn string_methods_work() {
        let v =
            call_string(r#"return { f = function() return ("ab"):upper() .. ("x"):rep(2) end }"#);
        assert_eq!(v, "ABxx");
    }

    #[test]
    fn load_rejects_global_write() {
        assert!(
            ScriptEngine::new()
                .load("test", "x = 1 return {}")
                .unwrap_err()
                .contains("global 'x'")
        );
    }

    #[test]
    fn load_requires_a_table() {
        assert!(
            ScriptEngine::new()
                .load("test", "return 1")
                .unwrap_err()
                .contains("must return a table")
        );
    }

    #[test]
    fn infinite_loop_hits_the_budget() {
        let m = script_err(call_f("return { f = function() while true do end end }"));
        assert!(m.contains("instruction budget"), "{m}");
    }

    #[test]
    fn budget_applies_at_load() {
        let err = ScriptEngine::new()
            .load("test", "while true do end return {}")
            .unwrap_err();
        assert!(err.contains("instruction budget"), "{err}");
    }

    #[test]
    fn budget_resets_per_call() {
        let e = ScriptEngine::new();
        let t = e
            .load(
                "test",
                "return { f = function() for i = 1, 60000 do end end }",
            )
            .unwrap();
        let f = t.get("f").unwrap();
        e.call::<_, ()>(&f, ()).unwrap();
        e.call::<_, ()>(&f, ()).unwrap();
    }

    #[test]
    fn memory_cap_is_a_fault() {
        let r = call_f(r#"return { f = function() return string.rep("x", 40 * 1024 * 1024) end }"#);
        assert!(matches!(r, Err(CallError::Fault(_))), "{r:?}");
    }

    #[test]
    fn engine_is_send_and_sync() {
        fn assert<T: Send + Sync>() {}
        assert::<ScriptEngine>();
    }
}
