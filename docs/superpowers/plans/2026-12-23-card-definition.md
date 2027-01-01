# Card Definition Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cards, keywords and monsters are defined by RON data plus sandboxed Lua 5.4 scripts. The engine has no keyword-specific code left. Units gain activated abilities and tapping. AIs read the Lua (comments removed) and never the human text. The 15 cards and 4 monsters play exactly as before.

**Architecture:**
- A new `script` module in `akashic-core` owns one sandboxed Lua state per `CardLibrary`:
  - loading checks each script's bytecode;
  - loaded scripts are frozen in place;
  - calls have an instruction budget.
- The battle asks scripts two kinds of questions through `battle/hooks.rs`:
  - **rule queries**, folded through the unit's layers (base, own, equipment, temporary);
  - **events**, dispatched with rollback on script error.
- Scripts reach the battle only through a scoped `ctx` userdata (`battle/ctx.rs`), whose permissions depend on the mode it runs in.
- A golden record of random battles, made before anything changes, proves the migration changes nothing in play.

**Tech Stack:** Rust 2024; `mlua` 0.12.3 (features `lua54`, `vendored`, `send`; bundles Lua 5.4.9 via lua-src 551.1.1); ron 0.12; serde; thiserror; rand / rand_chacha 0.10.

**Spec:** `docs/superpowers/specs/2026-12-21-card-definition-design.md`. It amends `2026-12-17-combat-system-design.md` and `2026-12-17-ai-player-design.md`.

## Global Constraints

- Docs and code comments in English. `akashic-core/src` does no file I/O: callers pass sources in, and only tests and `akashic-agent` read files.
- `Battle` stays `Clone + Send`. `CardLibrary` is shared as `Arc<CardLibrary>` and must be `Send + Sync`. `mlua::Lua` and `mlua::Table` are both with the `send` feature (verified with mlua 0.12.3).
- Data layout:
  - `data/cards.ron`, `data/monsters.ron`, `data/keywords.ron`;
  - `data/scripts/{cards,monsters,keywords}/<id>.lua`, keyed `"cards/<id>"`, `"monsters/<id>"`, `"keywords/<id>"`.
  - Every keyword must have a script. A script with no matching definition is a load error.
- Hook names, exact:
  - queries: `can_attack can_reach can_activate can_be_targeted attack defense damage_dealt damage_taken upkeep`;
  - events: `on_play on_enter on_leave on_turn_start on_turn_end on_attacked on_damaged on_death`;
  - other script fields: `target filter abilities next_intent`;
  - ability fields: `target filter cost run`.
- Script fields allowed, by owner:
  - keyword: queries and events except `on_play`;
  - creature or equipment card: queries, events except `on_play`, and `abilities`;
  - one-shot card (consumable, alteration, phenomenon, skill): `target filter on_play`;
  - monster: queries, events except `on_play`, `abilities` and `next_intent`.
- Target strings: `none ally_unit enemy_unit any_unit all_enemies`.
- Calling convention:
  - keyword hooks get `(ctx, self, n, ...args)`, where `n` is the keyword parameter or `nil`;
  - card and monster script hooks get `(ctx, self, ...args)`;
  - query hooks get the current value as their last argument and return the new value, or `nil` to keep it.
- `ctx` API names: exactly those of spec §5.9. Units are integer ids.
- Limits:
  - an instruction budget of 100 000 per outermost hook call, checked every 1 000 instructions;
  - a Lua memory cap of 32 MiB;
  - a trigger depth of 16;
  - amounts passed to `ctx` must be integers in `0..=1_000_000` (Attack tokens `-1_000_000..=1_000_000`); anything else is a script error.
- Sandbox globals, exactly:
  - base: `assert error ipairs pairs(sorted) select tonumber tostring(primitives only) type`;
  - `string`: `byte char len lower rep reverse sub upper`;
  - `table`: `concat insert move pack remove sort unpack`;
  - `math`: `abs ceil floor fmod max min tointeger type ult maxinteger mininteger`;
  - `utf8`: all of it;
  - nothing else. No Lua patterns, because their C time escapes the instruction budget. No `pcall`, so budget and memory errors cannot be caught.
- `crates/akashic-core/tests/golden/random_battles.txt` is written once, in Task 1, and never re-blessed. Only the test's event projection may change, and only to follow a type change.
- No test calls a live API or a real agent. Never log or print a credential.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Work on branch `card-definition`.
- Every task ends green on `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.

## Review Focus

1. **Hostile or buggy scripts at runtime** (an infinite loop, a huge allocation, `error()`, a float, a wrong return type, a bad unit id, a negative amount).
   - Expected: a script error with rollback, or a battle fault. Never a panic or a hang.
   - Tests: Task 3 (budget, memory), Task 7 (rollback), Task 8 (floats, ids, ranges), Task 11 (fault).
2. **Hidden nondeterminism**: addresses through `tostring`, `pairs` order, state kept in globals, upvalues or library tables across calls, battles or trial clones.
   - Tests: Task 2 (bytecode check), Task 3 (sandbox, freezing), Task 7 (the auto plan leaves the battle unchanged), Task 8 (memory clones with the battle and never leaks between battles).
3. **Cascades and re-entrancy**: `on_damaged` that deals damage, `on_death` that kills, nested queries inside acting calls.
   - Tests: Task 8 (depth limit), Task 9 (death chains).
4. **Stale unit ids**: an ability intent whose target died, `ctx` calls on removed units, statuses on dying units.
   - Tests: Task 8 (bad id), Task 11 (dead intent target).
5. **Human text reaching an AI**: `text.effect`, ability text, keyword templates, flavor, Lua comments.
   - Expected: never in `render_text`, `card_info`, `keyword_info` or tool results.
   - Tests: Task 12, Task 13.

---

## File Structure

`crates/akashic-core/src/`:

- `script/mod.rs`: `ScriptEngine` (the Lua state, load, budgeted calls), `CallError`, limits.
- `script/sandbox.rs`: sandbox environment, sorted `pairs`, `tostring`, in-place freezing.
- `script/bytecode.rs`: `check_no_outer_state`, the load-time static check.
- `script/strip.rs`: `strip_comments` (public).
- `data.rs`: RON definitions.
- `library.rs`: `LibrarySources`, `CardLibrary::load`, validation, diagnostics.
- `battle/hooks.rs`: layers, rule-query folds, event dispatch, rollback, trigger depth.
- `battle/ctx.rs`: the `Ctx` userdata and its modes.
- `battle/ability.rs`: activated abilities.
- The existing `battle/{mod,unit,play,combat,enemy,action,zones}.rs` are changed in place.
- `text.rs`: the AI board (`render_text`) and the human board (`render_human`).
- `info.rs`: `card_info`, `keyword_info`, `human_card_text`, `keyword_hover_text`.

Tests in `crates/akashic-core/tests/`:

- new: `golden.rs` (with `golden/random_battles.txt`), `rules.rs`, `attacks.rs`, `effects.rs`, `lifecycle.rs`, `abilities.rs`, `monsters.rs`, `info.rs`;
- existing tests are updated where a type changed;
- `common/mod.rs` gains library builders.

Data: `data/keywords.ron`, `data/scripts/keywords/{ranged,counter,upkeep}.lua`, `data/scripts/cards/{ember,frost_wind,potion,bomb,harden,sharpen,focus,drain}.lua`.

Agent and CLI: `akashic-agent/src/{setup,table,prompt,driver}.rs` and `akashic-cli/src/main.rs`.

---

### Task 1: Golden record of today's play

**Files:** Create `crates/akashic-core/tests/golden.rs` and `crates/akashic-core/tests/golden/random_battles.txt`.

**Interfaces:**
- Produces:
  - `fn project(event: &Event) -> Option<String>` and `fn action_text(action: &Action) -> String` (test-local). Later tasks edit only these two functions, and the library loading.
  - The blessing switch: env `AKASHIC_BLESS_GOLDEN=1`.

- [ ] **Step 1: Write the test `random_battles_match_the_golden_record`**

The test drives random battles and writes one line per action and per event.

Setup:
- Library from `data/cards.ron` and `data/monsters.ron` (`include_str!`, as `soak.rs` does).
- Deck: all 15 card ids, once each, in `cards.ron` order.
- Encounters, cycling by seed: `[["slime","goblin"], ["goblin","bandit_archer"], ["shell_beetle","slime"], ["shell_beetle","bandit_archer"]]`.
- Seeds `0..80`; player HP 40/40, ATK 2, back row; `shuffle_deck: true`.
- Chooser: `ChaCha8Rng::seed_from_u64(seed + 10_000)`. At most 300 actions per battle.

Each step:
- With `rng.random_range(0..4) == 0` and a non-empty `attack_options()`, build a custom declaration: each attacker joins with `random_bool(0.5)` and gets a random target from its list. If nobody joins, fall through to the next case.
- Otherwise apply `legal_actions()[rng.random_range(0..len)]`.

Output, one line each:
- `== seed {s} enemies {a,b}` at the start of a battle;
- `> {action_text}` per action;
- one projected line per event;
- `end {phase:?} turn {t} units [U0 40/40, ...]` at the end (all living units, id order, `hp/max_hp`).

Projection (exact):

| Event | Line |
|---|---|
| `TurnStarted` | `turn {n}` |
| `EnergySet` | `energy {n}` |
| `Drew` | `drew C{c}` |
| `Reshuffled` | `reshuffled` |
| `IntentTelegraphed` | `intent U{u} attack {d}` or `intent U{u} token {attack\|defense} {n:+} {self\|all_allies}` |
| `CardPlayed` | `played C{c}` |
| `Summoned` | `summoned U{u} {row:?}` |
| `Equipped` | `equipped C{c} U{u}` |
| `Stocked` | `stocked C{c} S{slot}` |
| `Attacked` | `attacked U{a} U{t} {d}` |
| `Damaged` | `damaged U{u} {n}` |
| `Healed` | `healed U{u} {n}` |
| `TokenAdded` | `token U{u} {attack\|defense} {n:+}` |
| `EnergyGained` | `gained energy {n}` |
| `Died` | `died U{u}` |
| `HandDiscarded` | `discarded C1,C2` |
| `UpkeepPaid` | `upkeep {n}` |
| `BattleEnded` | `ended {outcome:?}` |

`action_text`:
- `play C{c} {row:?} U{t}` (`-` for none);
- `use S{slot} U{t}`;
- `attacks U1>U5,U2>U6`, or `attacks none`.

Comparison:
- With the env var set, write the file and pass.
- Otherwise read the file and `assert_eq!` line by line. On a mismatch, report the first differing line number with 5 lines of context.

Coverage asserts, on the whole output:
- at least one each of `upkeep `, `equipped `, `stocked `, `token U`;
- at least one each of `ended Victory` and `ended Defeat`;
- at least one battle where an `attacked` line is followed, in the same batch, by a `damaged` line for the attacker (Counter fired).

- [ ] **Step 2: Bless the record**

Run: `AKASHIC_BLESS_GOLDEN=1 cargo test -p akashic-core --test golden`
Expected: PASS; `tests/golden/random_battles.txt` exists (thousands of lines).

- [ ] **Step 3: Check it against itself**

Run: `cargo test -p akashic-core --test golden`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add crates/akashic-core/tests/golden.rs crates/akashic-core/tests/golden/random_battles.txt
git commit -m "Record random battles as a golden file before the card format changes"
```

---

### Task 2: Static check of script bytecode

**Files:**
- Modify: `crates/akashic-core/Cargo.toml` (add `mlua = { version = "0.12.3", features = ["lua54", "vendored", "send"] }`), `src/lib.rs` (`mod script;`).
- Create: `src/script/mod.rs` (module skeleton), `src/script/bytecode.rs` (with `#[cfg(test)] mod tests`).

**Interfaces:**
- Produces: `pub(crate) fn check_no_outer_state(bytecode: &[u8]) -> Result<(), String>`.
  - Input: `Function::dump(false)` of a compiled chunk.
  - Errors:
    - `"assigns to global '{name}'"` for `SETTABUP` whose upvalue is `_ENV`;
    - `"assigns to outer local '{name}'"` for `SETUPVAL` whose upvalue resolves to a local of the main chunk or to `_ENV`;
    - `"unsupported bytecode"` for a bad header.

- [ ] **Step 1: Write the failing tests**

Each test compiles the source with `Lua::new().load(src).into_function()?.dump(false)`.

| Test | Source | Expected |
|---|---|---|
| `rejects_global_assignment` | `x = 1 return {}` | Err contains `global 'x'` |
| `rejects_global_assignment_in_function` | `return { f = function() y = 2 end }` | Err contains `global 'y'` |
| `rejects_assignment_to_chunk_local` | `local n = 0 return { f = function() n = n + 1 end }` | Err contains `outer local 'n'` |
| `rejects_through_nested_closures` | `local n = 0 return { f = function() return function() n = 1 end end }` | Err |
| `rejects_env_reassignment` | `return { f = function() _ENV = {} end }` | Err |
| `accepts_hook_local_in_inner_closure` | `return { f = function() local c = 0 local g = function() c = c + 1 end g() return c end }` | Ok |
| `accepts_load_time_chunk_locals` | `local t = {} t.x = 1 local n = 0 n = 2 return t` | Ok |
| `rejects_garbage` | bytes `b"not bytecode"` | Err |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core script::bytecode`
Expected: FAIL (function missing).

- [ ] **Step 3: Implement `check_no_outer_state`**

Parse the Lua 5.4 dump format. Check every detail against `lundump.c` and `lopcodes.h` in `~/.cargo/registry/src/*/lua-src-551.1.1/lua-5.4.9/`.

Header:
- `\x1bLua`, `0x54`, `0`, `\x19\x93\r\n\x1a\n`;
- sizes 4/8/8;
- `LUAC_INT` (8 bytes), `LUAC_NUM` (8 bytes);
- 1 byte: the main chunk's upvalue count.

Function, in this order:
- `source`(string), `linedefined`(varint), `lastlinedefined`(varint);
- `numparams`, `is_vararg`, `maxstacksize` (bytes);
- code: n, then n × u32 little-endian;
- constants: n, then each a tag (`0` nil, `1` false, `17` true, `3` int 8 bytes, `19` float 8 bytes, `4`/`20` string);
- upvalues: n × (`instack`, `idx`, `kind`) bytes;
- protos: n × function;
- debug: lineinfo n bytes, abslineinfo n × (varint, varint), locvars n × (string, varint, varint), upvalue names n × string.

Encodings:
- varint: MSB-first 7-bit groups; the last byte has bit `0x80` set.
- string: size varint; `0` means null; otherwise `size-1` bytes follow.

Instructions:
- opcode = `i & 0x7F`; `A = (i >> 7) & 0xFF`; `B = (i >> 16) & 0xFF`;
- `SETUPVAL = 10` (`UpValue[B] := R[A]`);
- `SETTABUP = 15` (`UpValue[A][K[B]] := RK(C)`).

Which upvalues count as outer:
- In the main function every upvalue is outer (it has only `_ENV`).
- In a child of function P, upvalue `(instack, idx)` is outer when:
  - `instack == 1` and P is main; or
  - `instack == 0` and P's upvalue `idx` is outer.

Names come from the upvalue name list. A `SETTABUP` counts as a global write when the upvalue's name is `_ENV`; its key name is the string constant `K[B]`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p akashic-core script::bytecode`
Expected: PASS (8 tests).

- [ ] **Step 5: Commit**

```bash
git add crates/akashic-core/Cargo.toml Cargo.lock crates/akashic-core/src/lib.rs crates/akashic-core/src/script
git commit -m "Reject Lua scripts that assign to globals or top-level locals"
```

---

### Task 3: The sandboxed script engine

**Files:**
- Modify: `src/script/mod.rs`.
- Create: `src/script/sandbox.rs`.
- Tests: `#[cfg(test)] mod tests` in `src/script/mod.rs`.

**Interfaces:**
- Consumes: `check_no_outer_state` (Task 2).
- Produces:

```rust
pub(crate) const INSTRUCTION_BUDGET: u32 = 100_000;
pub(crate) const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
pub(crate) enum CallError { Script(String), Fault(String) } // Fault = memory error only
pub(crate) struct ScriptEngine { /* lua, private debug.getupvalue, sandbox tables */ }
impl ScriptEngine {
    pub(crate) fn new() -> ScriptEngine;
    /// Compile, static-check, run in a fresh env under budget, require a table, deep-freeze.
    pub(crate) fn load(&self, name: &str, source: &str) -> Result<mlua::Table, String>;
    /// Budgeted call. The budget resets only at the outermost call on this thread.
    pub(crate) fn call<A: mlua::IntoLuaMulti, R: mlua::FromLuaMulti>(&self, f: &mlua::Function, args: A) -> Result<R, CallError>;
    /// Same, with `ctx` created in an `mlua` scope and passed as the first argument.
    pub(crate) fn call_with<T: mlua::UserData, A: mlua::IntoLuaMulti, R: mlua::FromLuaMulti>(&self, f: &mlua::Function, ctx: T, args: A) -> Result<R, CallError>;
}
```

`call_with` takes a non-`'static` `T`. Use `Scope::create_userdata` (verified with mlua 0.12.3: a userdata holding `&mut` works).

- [ ] **Step 1: Write the failing tests**

| Test | What it does | Expected |
|---|---|---|
| `sandbox_hides_unsafe_globals` | for each of `io os package debug coroutine require load loadfile dofile collectgarbage print next rawset rawget rawequal rawlen setmetatable getmetatable pcall xpcall`, plus `string.dump string.format string.find string.gsub string.gmatch string.match math.random math.randomseed math.sin math.sqrt math.pi math.huge`, plus `("").dump`: load `return { v = <expr> }` | `v` is nil |
| `tostring_refuses_tables` | `f = function() return tostring({}) end` | `Err(Script)` containing `tostring` |
| `pairs_visits_keys_in_fixed_order` | insert keys `b, 3, a, 1, 2`; concatenate `pairs` order | `"1,2,3,a,b"` |
| `pairs_rejects_other_key_types` | key `1.5`, then key `{}` | `Err(Script)` |
| `returned_tables_are_frozen` | `local M = {x = {1}} function M.f() M.x[1] = 2 end return M`, call `f` | `Err(Script)` containing `frozen` |
| `table_insert_on_frozen_table_fails` | | `Err(Script)` |
| `library_tables_are_frozen` | `f = function() string.upper = nil end`, then `math.x = 1` | both `Err(Script)` |
| `frozen_tables_read_normally` | `local T = {10,20,30}`, f sums `ipairs(T)` and adds `#T + T[2]` | `83` |
| `string_methods_work` | `("ab"):upper() .. ("x"):rep(2)` | `"ABxx"` |
| `load_rejects_global_write` | `x = 1 return {}` | Err contains `global 'x'` |
| `load_requires_a_table` | `return 1` | Err contains `must return a table` |
| `infinite_loop_hits_the_budget` | `while true do end` in f | `Err(Script)` containing `instruction budget` |
| `budget_applies_at_load` | top-level `while true do end` | Err contains `instruction budget` |
| `budget_resets_per_call` | f runs `for i = 1, 60000 do end`; call twice | both Ok |
| `memory_cap_is_a_fault` | f does `string.rep("x", 40 * 1024 * 1024)` | `Err(CallError::Fault(_))` |
| `engine_is_send_and_sync` | compile-time `fn assert<T: Send + Sync>() {}` on `ScriptEngine` | compiles |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core script::tests`
Expected: FAIL.

- [ ] **Step 3: Implement the engine**

The Lua state:
- Create it with `unsafe { Lua::unsafe_new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::DEBUG, LuaOptions::new()) }`.
- Add a `SAFETY` comment: `debug` is captured privately, removed from globals, and never put in a script environment.
- Keep `debug.getupvalue` and `debug.getmetatable` as Rust-held `Function`s.

Sandbox library tables:
- Build them once, from the whitelist in Global Constraints.
- Set the string metatable's `__index` (reached through the private `debug.getmetatable("")`) to the sandbox `string` table.
- Add `pairs` and `tostring` as Rust functions.

Budget:
- `set_hook(HookTriggers::new().every_nth_instruction(1000), ..)` with a thread-local counter.
- Over 100 ticks, return `Err(runtime("instruction budget exceeded"))`.
- A thread-local depth counter resets the count when the outermost call (or a `load`) starts.

Freezing, in place, so references stay valid:
- Move a table's entries into a hidden store, then clear it.
- Set its metatable to `{__index = store, __newindex = error("attempt to modify a frozen table"), __len = #store, __frozen = store}`.
- Walk from the returned table and the env: keys, values, and the upvalues of Lua functions through `getupvalue`. Use a visited set keyed by `to_pointer()`.
- Sorted `pairs` iterates `__frozen` when present.

`load`:
- `load(src).set_name(name).set_environment(env)`, `into_function`, `dump(false)` → `check_no_outer_state`.
- Call it under budget, require a table, freeze.

Errors:
- Map `mlua::Error::MemoryError` (also when wrapped in `CallbackError`) to `Fault`.
- Map everything else to `Script(message)`.

Memory cap: `set_memory_limit(MEMORY_LIMIT)`, after setup.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p akashic-core script::`
Expected: PASS (all of Task 2 and Task 3).

- [ ] **Step 5: Commit**

```bash
git add crates/akashic-core/src/script
git commit -m "Add a sandboxed, budgeted Lua engine with frozen script tables"
```

---

### Task 4: Comment stripping for the AI view

**Files:**
- Create: `src/script/strip.rs`, with `#[cfg(test)] mod tests`.
- Modify: `src/lib.rs` (`pub use script::strip_comments;`).

**Interfaces:**
- Produces: `pub fn strip_comments(source: &str) -> String`.
- Rules:
  - Remove `--` line comments and `--[[ ]]` / `--[=*[ ]=*]` long comments.
  - Leave `'..'`, `".."` (with backslash escapes) and `[[..]]` / `[=*[..]=*]` strings intact.
  - Trim trailing whitespace on every line.
  - Drop lines that held text and are empty after stripping.
  - Keep originally blank lines.

- [ ] **Step 1: Write the failing tests**

| Test | Input | Expected |
|---|---|---|
| `removes_line_comments` | `"local x = 1 -- note\nreturn x\n"` | `"local x = 1\nreturn x\n"` |
| `drops_comment_only_lines` | `"-- header\nreturn {}\n"` | `"return {}\n"` |
| `removes_block_comments` | `"a --[[ x\n y ]] b\n"` | `"a  b\n"` |
| `removes_leveled_block_comments` | `"--[==[ ]] still ]==]\nreturn 1\n"` | `"return 1\n"` |
| `bracket_without_long_open_is_line_comment` | `"x --[ y\nz\n"` | `"x\nz\n"` |
| `keeps_dashes_in_strings` | `"local s = \"a -- b\" -- c\n"` | `"local s = \"a -- b\"\n"` |
| `keeps_escaped_quotes` | `"local s = 'it\\'s -- x'\n"` | unchanged |
| `keeps_long_strings` | `"local s = [==[ ]] -- ]==]\n"` | unchanged |
| `keeps_blank_lines` | `"a\n\nb\n"` | unchanged |
| `comment_at_end_of_input` | `"return 1 -- end"` | `"return 1"` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core script::strip`
Expected: FAIL.

- [ ] **Step 3: Implement `strip_comments`** as a single-pass lexer over bytes, as the rules above say.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p akashic-core script::strip`
Expected: PASS (10 tests).

- [ ] **Step 5: Commit**

```bash
git add crates/akashic-core/src/script/strip.rs crates/akashic-core/src/script/mod.rs crates/akashic-core/src/lib.rs
git commit -m "Strip Lua comments lexically for the AI view"
```

---

### Task 5: New data format: keywords by id, text, and script loading

This task changes the format, not the play. Keyword behavior stays in Rust for now, looked up by string id ("ranged", "counter", "upkeep"). Tasks 6 and 7 remove it. Effects stay as RON `Effect` lists until Task 8.

**Files:**
- Modify: `src/data.rs`, `src/library.rs`, `src/lib.rs`, `src/battle/{mod,unit,play,combat,enemy}.rs`, `src/text.rs`.
- Data: `data/cards.ron`, `data/monsters.ron`.
- Create: `data/keywords.ron`, and `data/scripts/keywords/{ranged,counter,upkeep}.lua` (each `return {}` for now).
- Tests: `tests/common/mod.rs`, `tests/library.rs` (rewritten), `tests/golden.rs`, `tests/soak.rs`, `tests/ai_view.rs`, `tests/play.rs` (`has_keyword("ranged")`).
- Agent: `crates/akashic-agent/src/{setup,lib}.rs`.

**Interfaces:**
- Consumes: `ScriptEngine::load` (Task 3).
- Produces:

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeywordRef(pub String, pub Option<i64>);           // RON: ("upkeep", Some(1))
pub struct CardDef { pub id, pub name, pub cost: u32, pub kind: CardKind,
    #[serde(default)] pub keywords: Vec<KeywordRef>, #[serde(default)] pub text: CardText, #[serde(default)] pub flavor: Option<String> }
pub enum CardKind { Creature { attack: u32, hp: u32 }, Equipment { attack: i32, hp: i32, defense: u32 }, /* one-shots unchanged until Task 8 */ }
#[derive(Default)] pub struct CardText { #[serde(default)] pub effect: Option<String>, #[serde(default)] pub abilities: BTreeMap<String, AbilityText> }
pub struct AbilityText { pub name: String, pub text: String }
pub struct KeywordDef { pub id: String, pub name: String, #[serde(default)] pub param: Option<String>, pub text: String }
pub struct MonsterDef { /* as now, plus */ #[serde(default)] pub keywords: Vec<KeywordRef>, #[serde(default)] pub text: CardText, #[serde(default)] pub intents: Vec<Intent> }
pub struct LibrarySources { pub cards: String, pub monsters: String, pub keywords: String, pub scripts: BTreeMap<String, String> }
impl CardLibrary {
    pub fn load(sources: &LibrarySources) -> Result<CardLibrary, LoadError>;   // replaces from_ron
    pub fn keyword(&self, id: &str) -> Option<&KeywordDef>;
    pub fn script_source(&self, key: &str) -> Option<&str>;                    // raw source, for get_card
    pub fn diagnostics(&self) -> Vec<String>;                                  // script errors seen so far (dedup, max 100)
    pub(crate) fn script(&self, key: &str) -> Option<&mlua::Table>;
    pub(crate) fn engine(&self) -> &ScriptEngine;
}
pub enum LoadError { Parse(String), DuplicateId(String), EmptyIntents(String),
    UnknownKeyword { owner: String, keyword: String }, KeywordParam { owner: String, keyword: String },
    MissingScript(String), OrphanScript(String), Script { script: String, message: String },
    AbilityText { owner: String, ability: String } }
// akashic-agent
pub fn load_library(data_dir: &Path) -> Result<CardLibrary, String>;  // reads the three .ron files and scripts/*/*.lua
```

Other details:
- `CardLibrary` stays `Clone` (scripts behind `Arc`) and gets a manual `Debug`.
- Data migration: `keywords: [Ranged]` becomes `keywords: [("ranged", None)]`, moved to the card's top level. `upkeep: 1` becomes `keywords: [("upkeep", Some(1))]`.
- `keywords.ron` holds `ranged`, `counter` and `upkeep` (param `"n"`), with spec §5.3 texts. The Ranged text is: "Can attack from the back row, and can attack units in the enemy back row."
- Script shape validation:
  - Top-level keys are allowed per owner (Global Constraints), and hooks are functions.
  - `target` is one of the target strings.
  - Each ability is a table with a required `run`; optional `target`, `filter` and `cost = { energy = int >= 0 }`; no other fields.
  - Ability ids match `text.abilities` keys exactly.
  - A monster needs non-empty `intents` or a `next_intent`.

- [ ] **Step 1: Write the failing library tests** in `tests/library.rs`, through new helpers in `tests/common/mod.rs`:
  - `data_sources() -> LibrarySources`, read from the repo's `data/`;
  - `sources(cards, monsters, extra_keywords_ron_entries, scripts: &[(&str, &str)]) -> LibrarySources`. It uses the shipped `keywords.ron` and keyword scripts, plus the extras.

| Test | Expected |
|---|---|
| `loads_the_shipped_data` | Ok; `keyword("upkeep").param == Some("n")` |
| `rejects_unknown_keyword` | card keyword `("flying", None)` → `UnknownKeyword { owner: "a", keyword: "flying" }` |
| `rejects_missing_keyword_param` | `("upkeep", None)` → `KeywordParam` |
| `rejects_unexpected_keyword_param` | `("ranged", Some(1))` → `KeywordParam` |
| `rejects_keyword_without_script` | extra keyword `x`, no script → `MissingScript("keywords/x")` |
| `rejects_orphan_script` | script `cards/nope` → `OrphanScript("cards/nope")` |
| `rejects_unknown_hook` | card script `return { on_jump = function() end }` → `Script { script: "cards/a", .. }`, message contains `on_jump` |
| `rejects_abilities_on_one_shots` | `Script` error |
| `rejects_ability_without_text` | → `AbilityText { owner, ability }` |
| `rejects_text_without_ability` | → `AbilityText { owner, ability }` |
| `rejects_bad_target` | `target = "everyone"` → `Script` |
| `rejects_script_syntax_errors` | `Script` |
| `rejects_global_writes_in_scripts` | `Script`, message contains `global` |
| `rejects_monster_without_intents` | no intents, no `next_intent` → `EmptyIntents` |
| `accepts_monster_with_next_intent_only` | Ok |
| `rejects_duplicate_ids` | → `DuplicateId` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test library`
Expected: FAIL (compile errors: `load`, `LibrarySources` missing).

- [ ] **Step 3: Implement the format, loading and validation; migrate the data and the engine**

Engine migration:
- `Unit.keywords: Vec<KeywordRef>`.
- `Unit::has_keyword(&str)`; combat.rs checks `"ranged"` / `"counter"`.
- `upkeep()` reads the `"upkeep"` keyword's parameter.
- `text.rs` prints keyword names from the library, with params.

Callers:
- `tests/common` `library()` uses `CardLibrary::load(&sources(..))`. `CARDS` and `MONSTERS` move to the new keyword syntax.
- `golden.rs` and `soak.rs` load `data_sources()`.
- The agent's `sample_battle` calls `load_library`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: PASS, golden included.

Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add -A data crates
git commit -m "Load cards, keywords and scripts from RON plus Lua sources"
```

---

### Task 6: Layers and rule queries; Ranged and Upkeep as scripts

**Files:**
- Create: `src/battle/hooks.rs`, `src/battle/ctx.rs`.
- Modify: `src/battle/{mod,unit,combat,enemy,play}.rs`, `src/text.rs`.
- Scripts: `data/scripts/keywords/ranged.lua`, `data/scripts/keywords/upkeep.lua`.
- Tests: `tests/rules.rs`; `tests/{play,turns,combat}.rs` (the `.attack()` / `.defense()` call sites).

**Interfaces:**
- Consumes: `CardLibrary::script`, `ScriptEngine::call_with`.
- Produces:

```rust
// unit.rs
pub enum Temporary { Token(Token) }        // Status added in Task 9
pub struct Unit { /* ... */ pub temporaries: Vec<Temporary>, pub tapped: bool /* used from Task 10 */ }
// replaces Unit.tokens / keywords / bonus_attack / bonus_defense; Unit::max_hp stays (bonus_hp stays)
impl Unit { pub fn tokens(&self) -> impl Iterator<Item = &Token>; }
// hooks.rs
pub(crate) enum HookOwner { Card(String), Monster(String), Keyword { id: String, param: Option<i64> } }
pub(crate) enum Step { Hook(HookOwner), Bonus { attack: i64, defense: i64 } }
impl Battle {
    pub(crate) fn steps(&self, unit: UnitId) -> Vec<Step>;   // layer order, keyword dedup (later wins)
    pub fn keywords(&self, unit: UnitId) -> Vec<KeywordRef>; // after dedup, layer order
    pub fn has_keyword(&self, unit: UnitId, id: &str) -> bool;
    pub fn can_attack(&self, unit: UnitId) -> bool;
    pub fn can_reach(&self, attacker: UnitId, target: UnitId) -> bool;
    pub fn can_be_targeted(&self, target: UnitId, source: UnitId, card: Option<&str>) -> bool;
    pub fn attack(&self, unit: UnitId) -> u32;
    pub fn defense(&self, unit: UnitId) -> u32;
    pub(crate) fn attack_from(&self, unit: UnitId, base: i64) -> i64;
    pub(crate) fn damage_dealt(&self, source: UnitId, target: Option<UnitId>, amount: i64) -> i64;
    pub(crate) fn damage_taken(&self, target: UnitId, source: UnitId, amount: i64) -> i64;
    pub(crate) fn upkeep_of(&self, unit: UnitId) -> u32;
}
// ctx.rs
pub(crate) enum Mode { Query, Choose, Attack, Act }
pub(crate) struct Ctx<'a> { /* Read(&Battle) | Write(&mut Battle), owner: HookOwner, mode, events: Vec<Event>, hits */ }
```

Layer steps for a unit, in order:
1. Own: the card or monster script, then innate keywords.
2. Equipment, for each piece in attach order: `Bonus { equipment attack, defense }`, then its card script, then its keywords.
3. Temporaries, in order: `Token(Attack n)` becomes `Bonus { attack: n }`, `Token(Defense n)` becomes `Bonus { defense: n }`.

Keyword dedup: drop every `Hook(Keyword)` step whose id appears again later.

Folds:
- An `i64` fold adds the bonuses that match the query (`attack` adds attack bonuses, `defense` adds defense bonuses; other queries ignore bonuses) and calls the hook when the owner's table defines it.
- `nil` keeps the value. A wrong type or a float is a script error: keep the value and push a diagnostic.
- Results are clamped at the end to `0..=u32::MAX`.

Base values:
- `can_attack`: alive, not summoning-sick, not tapped, front row.
- `can_reach`: the target is in the front row, or its side's front row is empty.
- `attack`: the printed value (player setup attack, creature attack, `MonsterDef.attack`).
- `defense`: 0.
- `damage_taken`: `max(amount - defense(target), 0)`.
- `upkeep`: 0.

`attackable_targets` keeps opponents that pass `can_reach` and `can_be_targeted(target, attacker, None)`.

Query args, after `self` (and `n`): `can_attack()`, `can_reach(target)`, `can_activate(ability_id)`, `can_be_targeted(source, card_or_nil)`, `attack()`, `defense()`, `damage_dealt(target_or_nil)`, `damage_taken(source)`, `upkeep()`. The value comes last.

`Ctx` read methods (every mode): `player allies enemies row hp max_hp attack defense has_keyword is_ready energy hand_size turn get`.
- `allies` / `enemies`: living units (HP > 0) of that side, in id order; `allies` includes the unit itself.
- `row`: `"front"` / `"back"`.
- `is_ready`: alive, not sick, not tapped.
- `get(self, key)`: 0 when unset.
- A bad unit id is a script error.

Scripts:
- `ranged.lua`: `can_attack` returns `value or ctx:is_ready(self)`; `can_reach` returns `true`.
- `upkeep.lua`: `upkeep` returns `value + n`.

Remove the `"ranged"` and `"upkeep"` code paths from Rust.

- [ ] **Step 1: Write the failing tests** in `tests/rules.rs`, with test-only keywords through `common::sources`:

| Test | Setup | Expected |
|---|---|---|
| `mod_keyword_can_grant_back_row_attacks` | keyword `sniper` (same script as ranged) on a back-row creature | `can_attack` is true; it reaches the enemy back row |
| `equipment_overrides_innate_keyword` | innate `pacifist` (`can_attack` returns false), equipment granting `brave` (returns `ctx:is_ready(self)`) | can attack. With the two swapped: cannot |
| `duplicate_keyword_later_layer_wins` | innate `("armor", 1)`, equipment `("armor", 3)`; `armor.defense` returns `value + n` | `defense == 3` |
| `stat_layers_keep_equipment_and_tokens` | creature script `attack = function(ctx, self, value) return 5 end`, equipment ATK +1, Attack token +2 | `attack == 8` |
| `float_from_query_keeps_value` | keyword `attack` returns `1.5` | attack unchanged; `library.diagnostics()` has an entry mentioning `float` |
| `can_be_targeted_blocks_cards_and_attacks` | monster with `untouchable` (`can_be_targeted` returns false) | no `PlayCard` targeting it in `legal_actions`; applying spark on it → `InvalidTarget`; not in `attackable_targets` |
| `upkeep_comes_from_the_keyword_script` | lord with `("upkeep", Some(2))` | the next turn's energy drops by 2 |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test rules`
Expected: FAIL.

- [ ] **Step 3: Implement steps, folds, the read-only `Ctx`, and the two scripts**; switch combat, enemy and text to the queries.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: PASS, golden included.

Run: clippy as in Global Constraints.
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add -A data crates
git commit -m "Answer rule queries through layered Lua hooks; Ranged and Upkeep become scripts"
```

---

### Task 7: Attack resolution through hooks; Counter as a script; trial auto attack

**Files:**
- Modify: `src/battle/{hooks,ctx,combat,enemy}.rs`, `src/event.rs`.
- Script: `data/scripts/keywords/counter.lua`.
- Tests: `tests/attacks.rs`; `tests/review_fixes.rs` (the existing Counter tests keep passing unchanged).

**Interfaces:**
- Consumes: Task 6 folds.
- Produces:

```rust
pub enum Event { /* ... */ ScriptError { hook: String, message: String }, TriggerSkipped { hook: String } }
pub(crate) struct Hit { pub from: UnitId, pub to: UnitId, pub amount: i64 }
pub(crate) const TRIGGER_DEPTH_LIMIT: u32 = 16;
impl Battle {
    pub(crate) fn resolve_attacks(&mut self, hits: Vec<Hit>) -> Vec<Event>;
    /// Calls `hook` on every step owner of `unit` that defines it, in layer order.
    pub(crate) fn dispatch(&mut self, unit: UnitId, hook: &str, args: HookArgs, mode: Mode) -> Vec<Event>;
}
```

`HookArgs` is a small enum or `Vec` of Lua-convertible values; its shape is the builder's.

Script errors and rollback, per hook call:
- Take `snapshot = self.clone()` first.
- On `CallError::Script`, restore it, push `ScriptError`, and add a diagnostic.
- On `CallError::Fault`, restore it, then end the battle. Until Task 11 adds `Outcome::Fault`, map a fault to a `ScriptError` event.

Trigger depth: `Battle.hook_depth` counts nesting. A call that would make depth 17 is skipped with `TriggerSkipped`.

Resolution order, exact:
1. For each declared hit, in order:
   - push `Attacked { attacker, target, damage: amount }` and the hit;
   - dispatch `on_attacked(attacker)` on the target in `Mode::Attack`, where `ctx:add_hit(from, to, n)` appends hits right after it.
   - Hits added this way never trigger `on_attacked`.
2. Compute each hit's final amount: `damage_taken(to, from, damage_dealt(from, Some(to), amount))`.
3. Apply all of them in order, as `min(hp)`, pushing `Damaged`.
4. Dispatch `on_damaged(source, dealt)` for each hit with `dealt > 0`, in order, in `Mode::Act`.
5. `finish_batch`.

Hit amounts:
- a player-side attack hit is `attack(attacker)`;
- a monster attack hit is `attack_from(monster, intent damage)`.

`Mode::Attack` allows reading, `random`, `get`, `set` and `add_hit`. Acting methods there are a script error: "only add_hit is allowed during attack resolution". `add_hit` in any other mode is a script error.

`counter.lua`: `on_attacked` calls `ctx:add_hit(self, attacker, ctx:attack(self))`.

`auto_attack_plan` keeps the old algorithm, with two changes:
- `damage_to(t)` is `damage_taken(t, a, damage_dealt(a, Some(t), attack(a)))`, uncapped as before;
- `safe(t)` resolves the single hit on `self.clone()` and checks that the attacker is still alive.

Remove `Keyword`-specific code.

- [ ] **Step 1: Write the failing tests** in `tests/attacks.rs`:

| Test | Setup | Expected |
|---|---|---|
| `mod_thorns_strikes_back` | keyword `thorns` (`on_attacked` adds a hit of `n`) at `("thorns", 2)` on a monster | the attacker takes `2 - defense` |
| `added_hits_do_not_trigger_on_attacked` | the player has thorns 2 and attacks a thorns-3 monster | player HP −3, monster HP −player ATK only |
| `auto_plan_avoids_mod_thorns` | a 2-HP attacker vs a `("thorns", 5)` monster | plan is empty |
| `auto_plan_leaves_the_battle_unchanged` | call `legal_actions()` twice | identical results; HP, energy and RNG-dependent next draw unchanged (compare `render_text` before and after, and a clone's next `apply`) |
| `script_error_rolls_back_the_hook` | `buggy.on_attacked`: `ctx:add_hit(self, attacker, 3); error("boom")` | the attacker takes no strike-back; a `ScriptError` with `boom`; the declared hit still lands |
| `add_hit_outside_attack_is_an_error` | `on_damaged` calls `add_hit` | `ScriptError` mentioning `add_hit` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test attacks`
Expected: FAIL.

- [ ] **Step 3: Implement dispatch, rollback, depth, `Mode::Attack`, the new resolution, `counter.lua` and the trial-based plan.** Add `ScriptError` and `TriggerSkipped` to the golden projection as `SCRIPT ERROR {hook}: {message}` and `SKIPPED {hook}`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: PASS, golden included.

Run: clippy.
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add -A data crates
git commit -m "Resolve attacks through Lua hooks; Counter becomes a script"
```

---

### Task 8: Card effects in Lua

**Files:**
- Modify: `src/data.rs` (remove `Effect`; one-shot kinds become unit variants), `src/library.rs`, `src/battle/{play,action,ctx}.rs`, `src/text.rs`, `src/lib.rs`.
- Data: `data/cards.ron`; create `data/scripts/cards/{ember,frost_wind,potion,bomb,harden,sharpen,focus,drain}.lua`.
- Tests: `tests/common/mod.rs` (scripts for `spark blizzard potion guard_up meditate drain`), `tests/effects.rs`, `tests/golden.rs` (none expected), `tests/ai_view.rs` (`damage 3` becomes `ctx:damage(target, 3)` once Task 12 lands; until then the one-shot summary is `"{kind}, target {target}"`, so assert `target enemy unit`).

**Interfaces:**
- Produces:

```rust
pub enum CardKind { Creature { attack: u32, hp: u32 }, Equipment { attack: i32, hp: i32, defense: u32 }, Consumable, Alteration, Phenomenon, Skill }
impl CardLibrary { pub fn card_target(&self, card_id: &str) -> TargetKind; } // script `target`, default None
```

Acting methods (`Mode::Act` only; elsewhere a script error naming the mode):
- `damage(unit, n)`: source = the ctx's `self`; amount = `damage_taken(t, self, damage_dealt(self, Some(t), n))`, capped by HP; pushes `Damaged`, then dispatches `on_damaged` when > 0.
- `heal(unit, n)`: as the old `heal`.
- `add_token(unit, "attack"|"defense", n)`: pushes `TokenAdded`.
- `draw(n)`.
- `gain_energy(n)`: pushes `EnergyGained`.

Also in `Act`, `Choose` and `Attack` mode:
- `random(n)`: 1..=n from the battle RNG, `1 <= n <= 1_000_000`.
- `set(self, key, int)`: per-instance memory in `Battle.memory: BTreeMap<(UnitId, String, String), i64>`, keyed by (unit, owner key such as `cards/drain`, key). `get` reads it.

Value rules:
- Arguments must be Lua integers; floats are script errors.
- Range limits as in Global Constraints.

Playing a one-shot (and using a stocked consumable), in order:
1. Pay the cost; take the card out of hand (or stock).
2. `CardPlayed`.
3. `on_play(ctx, player, target_or_nil)` in `Mode::Act`.
4. Discard the card.
5. `finish_batch`.

Targeting:
- `target` comes from the script (default `none`).
- `filter(ctx, self=player, candidate)` runs in `Mode::Query`. A non-boolean result or an error excludes the candidate.
- `can_be_targeted(candidate, player, Some(card_id))`.
- Equipment targets stay `ally_unit`, plus `can_be_targeted`.

Data migration, exact:

| Card | Target | `on_play` |
|---|---|---|
| ember | `enemy_unit` | `ctx:damage(target, 4)` |
| frost_wind | `all_enemies` | `for _, u in ipairs(ctx:enemies(self)) do ctx:damage(u, 2) end` |
| potion | `none` | `ctx:heal(ctx:player(), 6)` |
| bomb | `all_enemies` | damage 3 to each |
| harden | `ally_unit` | `ctx:add_token(target, "defense", 2)` |
| sharpen | `ally_unit` | `ctx:add_token(target, "attack", 2)` |
| focus | `none` | `ctx:gain_energy(1) ctx:draw(1)` |
| drain | `enemy_unit` | `ctx:damage(target, 3) ctx:heal(ctx:player(), 2)` |

Each card gets a `text.effect` in English.

- [ ] **Step 1: Write the failing tests** in `tests/effects.rs`:

| Test | Setup | Expected |
|---|---|---|
| `filter_limits_targets` | card with `filter` returning `ctx:hp(candidate) <= 3` | only enemies with HP ≤ 3 appear in `legal_actions`; others → `InvalidTarget` |
| `float_amount_is_a_script_error` | `ctx:damage(target, 1.5)` | `ScriptError`; no `Damaged`; the card is discarded and its cost paid |
| `negative_amount_is_a_script_error` | | `ScriptError` |
| `bad_unit_id_is_a_script_error` | `ctx:damage(999, 1)` | `ScriptError` |
| `random_is_seeded` | `ctx:damage(target, ctx:random(6))` | the same seed gives equal HP twice; across seeds 0..20 at least two results differ |
| `memory_is_per_battle_and_clones` | card: `ctx:set(self, "n", ctx:get(self, "n") + 1)`, then damage = `get` | played twice: damage 1 then 2; a clone made after the first play also deals 2; a fresh battle deals 1 |
| `queries_cannot_act` | keyword `can_attack` calls `ctx:damage(self, 1)` | value kept; no HP change; a diagnostic mentions `rule query` |
| `trigger_depth_is_limited` | high-HP monster with `echo` (`on_damaged`: `ctx:damage(self, 1)`), hit by spark | exactly 16 `Damaged` events and one `TriggerSkipped`; the battle continues |
| `spell_damage_is_reduced_by_defense` | an existing test | still passes |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test effects`
Expected: FAIL.

- [ ] **Step 3: Implement the acting API, `on_play`, script targets and filters; migrate the data and the test fixtures; delete `Effect` and the effect code.**

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: PASS, golden included.

Run: clippy.
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add -A data crates
git commit -m "Move card effects into Lua scripts"
```

---

### Task 9: Life-cycle events and statuses

**Files:**
- Modify: `src/battle/{unit,hooks,ctx,play,enemy,mod}.rs`, `src/event.rs`, `src/text.rs` (statuses on the unit line).
- Tests: `tests/lifecycle.rs`.

**Interfaces:**
- Produces:

```rust
pub struct Status { pub keyword: String, pub param: Option<i64>, pub turns: Option<u32> }
pub enum Temporary { Token(Token), Status(Status) }
pub enum Event { /* ... */ StatusAdded { unit: UnitId, keyword: String }, StatusRemoved { unit: UnitId, keyword: String } }
// ctx (Act): add_status(unit, keyword, n_or_nil, opts_or_nil{turns = int >= 1}), remove_status(unit, keyword)
```

Status rules:
- A status is a keyword hook in layer 4, in the order applied.
- Adding a keyword already present as a status removes the old one, then appends the new one.
- An unknown keyword, or a parameter that does not match the keyword's definition, is a script error.

Timing, exact (none of it emits anything for today's data, so the golden record holds):
- **Player turn start:** after the draws, dispatch `on_turn_start` to player-side units in id order. Untapping and clearing sickness happen before `TurnStarted`, where sickness is cleared today.
- **Player turn end:** after attacks resolve and before `HandDiscarded`:
  - `on_turn_end` for player-side units;
  - then statuses on player-side units with `turns` count down by 1; at 0 they are removed with `StatusRemoved`.
- **Monster turn:**
  - `on_turn_start` for enemy units;
  - token and ability intents, then attacks;
  - `on_turn_end` for enemy units;
  - enemy statuses count down;
  - then intents advance.
- **`on_enter`:**
  - after `Summoned`, on all of the unit's steps;
  - after `Equipped`, only on that equipment's script and keywords, with `self` = the wearer;
  - for each monster in id order at battle start, before the first `TurnStarted`.
- **Deaths in `finish_batch`:** loop while units at HP 0 remain unprocessed. Process them in id order:
  - push `Died`;
  - dispatch `on_death`, then `on_leave`, while the unit is still present;
  - then remove every processed unit.
  - After the loop, decide the outcome as today.

- [ ] **Step 1: Write the failing tests** in `tests/lifecycle.rs`:

| Test | Setup | Expected |
|---|---|---|
| `on_enter_runs_when_summoned` | creature `on_enter`: `ctx:gain_energy(1)` | energy = before − cost + 1 |
| `equipment_on_enter_sees_the_wearer` | equipment `on_enter`: `ctx:add_token(self, "attack", 1)` | the wearer's attack +1 beyond the equipment bonus |
| `on_death_can_kill_in_a_chain` | creature whose `on_death` deals 99 to each enemy; a spark-like card kills it | `Died` for it, then for the enemy; `Victory` |
| `on_turn_start_runs_for_the_side` | keyword `regen` (`on_turn_start`: `ctx:heal(self, 1)`) on a damaged player creature | +1 HP at the next player turn; enemies with regen heal at the monster turn start |
| `status_with_duration_expires` | card adds `("weak", nil, {turns = 1})` to a monster; `weak.attack` returns `value - 2` | the intent shows 2 less; after the monster turn, `StatusRemoved` and the full intent again |
| `readding_a_status_replaces_it` | add `("poison", 1)`, then `("poison", 3)` | exactly one poison status, param 3 |
| `remove_status_removes_it` | | `StatusRemoved` |
| `unknown_status_keyword_is_a_script_error` | | `ScriptError` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test lifecycle`
Expected: FAIL.

- [ ] **Step 3: Implement as specified.**

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace` and clippy.
Expected: PASS, clean, golden included.

- [ ] **Step 5: Commit**

```bash
git add -A crates
git commit -m "Add life-cycle hooks and keyword statuses with durations"
```

---

### Task 10: Activated abilities and tapping

**Files:**
- Create: `src/battle/ability.rs`.
- Modify: `src/battle/{action,play,enemy,hooks,unit}.rs`, `src/event.rs`, `src/library.rs` (parsed ability info), `src/text.rs` (`(tapped)` marker).
- Tests: `tests/abilities.rs`.

**Interfaces:**
- Produces:

```rust
pub enum Action { /* ... */ Activate { unit: UnitId, source: Option<CardInstanceId>, ability: String, target: Option<UnitId> } }
pub enum ActionError { /* ... */ UnknownAbility, CannotActivate }
pub enum Event { /* ... */ Activated { unit: UnitId, ability: String } }
pub struct AbilityInfo { pub unit: UnitId, pub source: Option<CardInstanceId>, pub id: String, pub name: String, pub target: TargetKind, pub energy: u32 }
impl Battle {
    pub fn abilities(&self, unit: UnitId) -> Vec<AbilityInfo>; // own first, then equipment in attach order; ids ascending
    pub fn can_activate(&self, unit: UnitId, source: Option<CardInstanceId>, ability: &str) -> bool;
}
```

`source: None` means the unit's own card or monster script.

Rules:
- `can_activate` base: the unit is on the player side, not summoning-sick, not tapped, and energy ≥ cost. Then the `can_activate(ability_id)` fold.
- Targets are relative to the activating unit's side. Generalize `validate_target(kind, target, side)`.
- An ability target must pass:
  - its `filter(ctx, self=unit, candidate)` (`Mode::Query`);
  - `can_be_targeted(candidate, unit, Some(source card id))`.
- Applying an ability, in order:
  1. pay energy;
  2. set `tapped = true`;
  3. push `Activated`;
  4. `run(ctx, self=unit, target_or_nil)` in `Mode::Act`;
  5. `finish_batch`.
- Untapping:
  - player-side units untap at the start of the player turn, together with clearing sickness;
  - enemies untap at the start of the monster turn.
- `legal_actions` order: `PlayCard`…, `UseStocked`…, then `Activate` (units by id; sources own, then equipment; ability ids ascending; target `None`, then units by id), then the attack plan, then the empty attack.

- [ ] **Step 1: Write the failing tests** in `tests/abilities.rs`.

Fixtures:
- `goblin_archer`: creature 1/2; ability `aimed_shot`, target `enemy_unit`, deals 2.
- `wand`: equipment; ability `zap`, `cost = { energy = 1 }`, target `enemy_unit`, deals 1.
- `relentless` keyword: `can_attack` returns `value or ctx:row(self) == "front"`.

| Test | Expected |
|---|---|
| `activation_taps_and_runs` | the enemy takes 2; the unit is tapped; an `Activated` event |
| `tapped_unit_cannot_attack_or_activate` | not in `attack_options`; no `Activate` for it; applying → `CannotActivate` |
| `summoning_sick_unit_cannot_activate` | `CannotActivate`, and not listed |
| `units_untap_next_turn` | `tapped == false` after a full round |
| `equipment_abilities_are_listed_with_their_source` | the archer with a wand lists `aimed_shot` (source `None`) and `zap` (source `Some(wand)`) |
| `energy_cost_is_checked_and_paid` | |
| `keyword_can_allow_attacking_after_activation` | a tapped relentless front-row unit is in `attack_options` |
| `every_listed_activation_is_accepted` | each `Activate` in `legal_actions` applies on a clone |
| `ability_filter_limits_targets` | |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test abilities`
Expected: FAIL.

- [ ] **Step 3: Implement as specified.**

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace` and clippy.
Expected: PASS, clean, golden included. The legal-action order for today's cards is unchanged.

- [ ] **Step 5: Commit**

```bash
git add -A crates
git commit -m "Add activated abilities that tap the unit"
```

---

### Task 11: Monster intents from Lua, monster abilities, and faults

**Files:**
- Modify: `src/data.rs` (`Intent`), `src/battle/{unit,enemy,mod,hooks,ctx}.rs`, `src/event.rs`, `src/text.rs`, `src/lib.rs`.
- Agent: `crates/akashic-agent/src/driver.rs`.
- Tests: `tests/monsters.rs`, `tests/turns.rs` and `tests/setup.rs` (Intent is no longer `Copy`), `tests/golden.rs` (projection follows the `Intent` change).

**Interfaces:**
- Produces:

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Intent { Attack { damage: u32 }, AddToken { token: Token, to: IntentTarget }, Ability { ability: String, target: Option<UnitId> } }
pub enum Outcome { Victory { player_hp: u32 }, Defeat, Fault }
impl Battle {
    pub fn intent(&self, unit: UnitId) -> Option<&Intent>;     // stored on the unit
    pub fn intent_damage(&self, monster: UnitId) -> Option<u32>;
    pub fn fault(&self) -> Option<&str>;
}
// Unit: intent: Option<Intent>, intent_cycle: usize (replaces intent_index)
```

Choosing an intent (at battle start, and at the end of each monster turn):
- With a `next_intent` script: call it in `Mode::Choose` (reading, `random`, `get`, `set`).
- It returns one of:
  - `{attack = n}`;
  - `{token = "attack"|"defense", amount = n, to = "self"|"all_allies"}`;
  - `{ability = id, target = unit_or_nil}`.
- An invalid table, or an error, means a script error and no intent: the monster idles.
- Without a script, cycle `intents` as today.

`intent_damage` is `clamp(damage_dealt(m, None, attack_from(m, damage)), 0, u32::MAX)`.

Ability intents run in phase 1 of the monster turn (with token intents, in id order):
- With no cost and no tap, `run(ctx, self=monster, target)` in `Mode::Act`.
- When the target is no longer present, the ability is skipped without an event.

Faults: `CallError::Fault` anywhere means:
- phase becomes `Finished(Outcome::Fault)`;
- the message is stored and returned by `fault()`;
- `BattleEnded(Fault)` is pushed;
- `legal_actions()` is empty.

Agent driver: `Outcome::Fault` maps to `BattleResult::Aborted(format!("script fault: {msg}"))`.

- [ ] **Step 1: Write the failing tests** in `tests/monsters.rs`:

| Test | Setup | Expected |
|---|---|---|
| `next_intent_replaces_the_list` | `next_intent` returns `{attack = ctx:turn() + 1}` | telegraphs 2, then 3 |
| `next_intent_random_is_deterministic` | same seed | same intents twice |
| `monster_ability_intent_runs` | `shaman`: ability `hex` (damage 3), intent `{ability = "hex", target = ctx:player()}` | the player loses 3 − defense in the monster turn |
| `ability_intent_shows_its_name` | | `render_text` contains `intent: Hex` |
| `dead_ability_target_is_skipped` | the target creature dies before the monster turn | no error; nothing happens |
| `strength_shows_in_the_telegraph` | innate `("strength", 2)` with `damage_dealt` returning `amount + n`, list intent `Attack(6)` | `intent_damage == 8`; the hit deals 8 − defense |
| `invalid_intent_is_a_script_error` | `{attack = 1.5}` | `ScriptError`, `intent()` is None, no attack |
| `memory_fault_ends_the_battle` | card `on_play` does `string.rep("x", 40 * 1024 * 1024)` | `Finished(Outcome::Fault)`; `fault()` is Some; no actions |

Agent test in `crates/akashic-agent/tests/driver.rs`: `fault_is_reported_as_aborted`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test monsters`
Expected: FAIL.

- [ ] **Step 3: Implement as specified.**

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace` and clippy.
Expected: PASS, clean, golden included.

- [ ] **Step 5: Commit**

```bash
git add -A crates
git commit -m "Let monsters choose intents and use abilities from Lua; faults end the battle"
```

---

### Task 12: What the AI and the human see

**Files:**
- Modify: `src/text.rs`, `src/lib.rs`.
- Create: `src/info.rs`.
- Tests: `tests/info.rs`, `tests/ai_view.rs`, `tests/review_fixes.rs` (replace `render_hides_attack_of_monsters_without_counter` with `render_shows_monster_attack`).

**Interfaces:**
- Produces:

```rust
pub fn render_text(battle: &Battle) -> String;    // AI board
pub fn render_human(battle: &Battle) -> String;   // same layout; cards show human text instead of scripts
pub fn card_info(battle: &Battle, card: &str) -> Result<String, String>;   // "U3" | "C2" | "S0" | card id | monster id
pub fn keyword_info(library: &CardLibrary, keyword: &str) -> Result<String, String>;
pub fn human_card_text(library: &CardLibrary, card_id: &str) -> String;
pub fn keyword_hover_text(library: &CardLibrary, keyword: &str, param: Option<i64>) -> Option<String>;
```

Formats, exact.

Unit line:
- `  [U{id}] {name} HP {hp}/{max} ATK {atk}`, then each of these when present:
  - ` DEF {d}` (when > 0);
  - ` {Keyword Name}[ {n}]` per keyword;
  - ` (tapped)`;
  - ` (summoning sick)`;
  - ` | statuses: {Name}[ {n}][ ({k} turns)], ...`;
  - ` | equipment: {names}`;
  - ` | intent: {attack N | token ... | {Ability Name}[ on U{t}]}`;
  - ` | can attack: U1, U2`.
- Monsters always show ATK.

Hand and stock lines:
- `  [C{c}] {name} (cost {n}) {summary}` (`[S{slot}] {name}` for stock), where `summary` is one of:
  - `creature ATK a HP h`;
  - `equipment ATK +a HP +h DEF +d` (only non-zero parts);
  - `{kind}, target {ally unit|enemy unit|any unit|all enemies|none}`.
- Then ` | {Keyword}[ {n}], ...` when it has keywords.
- Then, when the card has a script, `    script:` and the stripped source, each line indented 6 spaces.

Human view:
- The same layout, but each card line ends `: {human_card_text}`.
- `human_card_text` is `"Ranged. Upkeep 1. {effect} {Ability Name}: {text} ..."`, joined by single spaces, empty parts dropped.
- `keyword_hover_text` fills `{n}` in the template.

`card_info`:
- Lines `Card: {name} ({id})`, `Kind: {summary}`, `Cost: {n}`, `Keywords: ...`.
- `Abilities: {id} "{name}" (target ..., cost: tap[ + N energy])`.
- `Script:` plus the stripped source, or `Script: none`.
- For a unit:
  - first `Unit U{n}: {name}, {front|back} row, HP a/b, ATK c`;
  - then its card or monster section;
  - for a monster, the intent list or `Intents: chosen by script`;
  - then `Equipment: {name}` plus each card section.
- Unknown input: `Err("no unit, card or card id '{x}'")`.

`keyword_info`: `Keyword: {name} ({id})`, `Parameter: {n|none}`, `Script:` plus the stripped source.

Human text (`text.effect`, ability texts, keyword templates, flavor) appears only in `render_human`, `human_card_text` and `keyword_hover_text`.

- [ ] **Step 1: Write the failing tests** in `tests/info.rs`, and update `tests/ai_view.rs`:

| Test | Expected |
|---|---|
| `ai_board_shows_hand_scripts_without_comments` | a card script with `-- SECRET-COMMENT`: contains `ctx:damage(target, 3)`, not `SECRET-COMMENT` |
| `ai_never_sees_human_text` | `text.effect` `SECRET-EFFECT`, ability text `SECRET-ABILITY`, a keyword template `SECRET-KEYWORD`, flavor `SECRET-FLAVOR`: none appears in `render_text`, any `card_info` (unit, hand, id), or `keyword_info` |
| `human_board_shows_text_not_scripts` | contains `SECRET-EFFECT`, not `ctx:` |
| `unit_line_shows_keywords_statuses_and_tapped` | e.g. `Ranged`, `Upkeep 1`, `(tapped)`, `statuses: Weak (1 turns)` |
| `card_info_for_unit_includes_equipment_scripts` | |
| `card_info_rejects_unknown` | |
| `keyword_info_shows_param_and_script` | for `upkeep`: `Parameter: n`, `value + n` |
| `render_shows_monster_attack` | `[U2] turtle HP 10/10 ATK 2` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-core --test info --test ai_view --test review_fixes`
Expected: FAIL.

- [ ] **Step 3: Implement as specified.**

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace` and clippy.
Expected: PASS, clean.

- [ ] **Step 5: Commit**

```bash
git add -A crates
git commit -m "Show AIs card scripts and humans card text"
```

---

### Task 13: Agent tools, CLI, and the amended specs

**Files:**
- Modify: `crates/akashic-agent/src/{table,prompt}.rs`, `crates/akashic-agent/tests/{table,common/mod}.rs`, `crates/akashic-cli/src/main.rs`.
- Docs: `docs/superpowers/specs/2026-12-17-combat-system-design.md`, `docs/superpowers/specs/2026-12-17-ai-player-design.md`.

**Interfaces:**
- Consumes: `card_info`, `keyword_info`, `render_human`, `Action::Activate`, `AbilityInfo`.
- Produces: `tool_specs()` returns 5 tools, in this order: `get_board`, `take_action`, `declare_attacks`, `get_card`, `get_keyword`.
  - `get_card`:
    - description: `Show a card's full definition: stats, keywords and its Lua script. 'card' is a unit (U3), a card in your hand (C2), a stocked card (S0) or a card id.`;
    - params `{card: string}`, required; `additionalProperties: false`.
  - `get_keyword`:
    - description: `Show a keyword's definition: its parameter and its Lua script.`;
    - params `{keyword: string}`, required.
  - Results are wrapped by `fence_game_data`. Bad input is a rejected call, like any other.

`describe_action` for `Activate`: `activate U3 Goblin Archer: Aimed Shot on U5 Slime`. When the ability comes from equipment, add ` (Wand)` after the ability name.

`SYSTEM_PROMPT`:
- Replace the Ranged / Counter / upkeep rule lines with:
  - "Keywords and card effects are defined by Lua scripts. Cards in your hand show their script; use get_card for units, monsters and other cards, and get_keyword for keywords."
  - "Some units have activated abilities, listed as actions. Activating one taps the unit: a tapped unit cannot attack or activate again this turn."
- Keep the `<game_data>` warning paragraph unchanged.

CLI human mode prints `render_human`.

Specs: add an "Amended by the card definition design (2026-12-21)" note to:
- combat §5.4, §5.7, §5.8, §6 and §7;
- the AI player tools section.

Each note states the change from spec §6.

- [ ] **Step 1: Write the failing tests** in `crates/akashic-agent/tests/table.rs`:

| Test | Expected |
|---|---|
| `tools_include_get_card_and_get_keyword` | names in the order above |
| `get_card_returns_the_fenced_script` | `{"card": "ember"}` → starts with `<game_data>`, contains `ctx:damage` |
| `get_card_unknown_is_rejected` | `is_error` |
| `get_keyword_returns_the_script` | `ranged` → contains `can_reach` |
| `get_keyword_never_shows_template_text` | does not contain the `keywords.ron` text for ranged |
| `activation_is_described_with_its_source` | an inline library with the archer and the wand (as in Task 10): `describe_action` gives `activate U1 Goblin Archer: Zap (Wand) on U2 ...` |

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p akashic-agent --test table`
Expected: FAIL.

- [ ] **Step 3: Implement the tools, prompt and CLI changes; amend the two specs.**

- [ ] **Step 4: Run the full verification**

Run: `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.
Expected: PASS, golden included; clean.

Run: `cargo run -q -p akashic-cli -- --player random --games 5 --seed 3`
Expected: a summary with `games: 5`.

- [ ] **Step 5: Commit**

```bash
git add -A crates docs/superpowers/specs
git commit -m "Give AI players get_card and get_keyword; show human card text in the CLI"
```
