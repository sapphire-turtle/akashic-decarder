# Card definition: stats as data, effects and keywords in Lua

Date: 2026-12-21. Status: approved in conversation, pending written review.

Builds on [the combat system design](2026-12-17-combat-system-design.md) and
[the AI player design](2026-12-17-ai-player-design.md). Where this document
changes them, it says so in section 6.

## 1. Intent

Before tuning balance we want a real set of test cards, and before writing
them we want a card format that will last. Today a card's effects are picked
from a fixed list in Rust (`Effect` in `akashic-core`), and the two keywords,
Ranged and Counter, are hard-coded in the combat code. That is too narrow for
mods and for the cards we want to write.

The new format keeps common stats (cost, HP, attack, ...) as plain data, and
moves effects and keywords into Lua scripts. Three reasons:

1. **Freedom for mods.** Anyone can write a new effect or a new keyword, not
   only pick from a list in the engine.
2. **No natural-language text in front of an AI.** A card's rules text is a
   path for prompt injection. AIs are shown the Lua definition instead, never
   the human description.
3. **Precision.** Some effects are hard to grasp from natural language (MTG
   has well-known examples). A human gets it once it is explained; an AI agent
   has to re-derive it every game, and reading code is something AIs do well.
   The code is the rule.

A malicious script can still try to talk to the AI (through identifiers or
string literals); we accept that. The gain is that an AI reads exactly what
the card does.

## 2. Goals, non-goals, anti-goals

### Goals

- Cards, keywords and monsters are defined by data files plus Lua 5.4 scripts.
- Lua can do two things:
  - **react to events** (a card is played, a unit attacks, takes damage,
    dies, a turn starts, ...);
  - **answer rule queries** that the engine asks (can this unit attack, can
    it reach that target, how much damage does it deal or take, ...).
- Ranged, Counter and Upkeep become ordinary Lua keywords; the engine has no
  keyword-specific code left.
- Units can have **activated abilities**, used in the card phase, that tap
  the unit (section 5.6).
- Monsters use the same system, including their intent patterns.
- AIs see the Lua source (comments removed); humans see short text built from
  keyword names and hand-written text.
- Scripts are sandboxed and deterministic, so battles replay exactly and can
  later be synchronized over P2P.
- The existing 15 cards and 4 monsters are migrated with no change in play.

### Non-goals (later)

- Writing the new test card set (next step, after this format exists).
- Mod packaging, loading order, overriding another mod's card.
- Localization of the human text.
- The GUI (hover text, "show code" button, ability submenu) beyond what the
  engine must provide for it.
- New card mechanics beyond what is listed in section 5.9 (summoning tokens,
  moving rows, ...). The API is designed to grow.

### Anti-goals (failure even if it technically works)

- An AI is shown free text written by a card author, other than names.
- A keyword-level rule is still hard-coded in Rust, so a mod cannot write its
  own Ranged.
- The same seed and the same actions give different results on two machines,
  or across runs.
- A buggy or hostile script crashes the game, hangs it, or reaches the file
  system, the OS or the network.
- Rules that feel arbitrary to players. (We dropped "one activated ability per
  unit" for this reason: if a unit can do two things, it can do two things.)

## 3. Constraints

- Lua 5.4 through the `mlua` crate (vendored build). Rust 2024, as the rest of
  the workspace.
- `akashic-core` stays headless and deterministic (combat spec §6). Battles
  are cloned today (the AI player wraps one in `Arc<Mutex<..>>`), so a battle
  must stay `Clone + Send`.
- Card data stays under MIT OR Apache-2.0, like the code. Scripts count as
  card data.
- Card and ability names are natural language and are still shown to AIs;
  they stay inside the `<game_data>` fence (AI player fix, PR #3).

## 4. Approaches considered

| Question | Options | Chosen | Why |
|---|---|---|---|
| What Lua may do | A. only react to events / B. react to events and answer rule queries | B | Ranged is a rule change, not an event; with A, mods could never write a new attack rule |
| Text for humans | A. hand-written per card / B. keywords carry a text template, cards add text only for their own effects / C. no text, show code | B | Most effects are keywords, so hand-written text that can drift from the code stays small; the GUI can show the code to anyone who doubts the text |
| Keywords on a card's text | spell out the keyword's effect / name only | Name only (with its number) | GUI shows the keyword text on hover; AIs call `get_keyword` |
| When an AI sees a card's own script | A. inline for cards in hand, on request otherwise / B. always on request | A | Deciding whether to play a card needs its effect; card scripts are short. Units, equipment on the field and monsters show name, stats and keywords, and `get_card` gives the rest |
| Lua runtime | Lua 5.4 (mlua) / Luau (mlua) / piccolo | Lua 5.4 | The most common Lua, so mod authors and AIs read it best; native integers make deterministic arithmetic easy. Luau has floats only and its own syntax; piccolo is immature |
| Monsters | own system / same system as cards | Same | One mechanism to learn, mod and show to AIs |
| Activated abilities per unit | one / any number | Any number | One per unit forced a rule on equipment ("can't equip a second ability") that players would find arbitrary. With several, the UI shows a submenu |
| Activation and attacking | both / exclusive by default | Exclusive by default (activation taps the unit) | Units acting several times per turn clash with telegraphed enemy intents. A keyword can still allow it through a rule query |
| Rule query conflicts | unordered / layered, later wins | Layered (5.5) | "You equip something because it is better": equipment overrides the unit's own traits, temporary effects override both |

## 5. Design

### 5.1 Files

```
data/
  cards.ron            stats, keywords, human text (one list, as today)
  monsters.ron         stats, keywords, human text, simple intents
  keywords.ron         keyword names, parameters, human text templates
  scripts/
    cards/<id>.lua     a card's own effects and abilities (optional)
    monsters/<id>.lua  a monster's own abilities and intent function (optional)
    keywords/<id>.lua  a keyword's behavior (required for every keyword)
```

- Scripts are found by id: no paths in the data, so data cannot point a
  script at an arbitrary file.
- **Rule: a `.lua` file contains nothing meant for humans.** Everything a human
  reads (names aside) lives in the `.ron` files. That keeps "the AI may see
  every Lua file" a rule you can check per file.
- A card or monster without a script is pure stats and keywords (e.g. a vanilla
  Golem).

### 5.2 Card data (RON)

Common fields stay as Rust structs. Sketch (field names are the builder's):

```ron
(
    id: "goblin_archer",
    name: "Goblin Archer",
    cost: 1,
    kind: Creature(attack: 1, hp: 2),
    keywords: [("ranged", None)],
    text: (
        // Card-specific effects only; keywords are never spelled out here.
        effect: None,
        abilities: {"aimed_shot": (name: "Aimed Shot", text: "Deal 2 damage to an enemy unit.")},
    ),
    flavor: None,
)
```

- `kind` keeps the six categories and their stats (creature attack/hp,
  equipment attack/hp/defense bonuses). `upkeep` leaves the struct and becomes
  the keyword `upkeep N`. The per-kind `effects` and `target` leave the struct
  and move to the script.
- `keywords`: list of (keyword id, optional integer parameter), e.g.
  `[("counter", None), ("upkeep", Some(1))]`. On equipment these are granted to
  the wearer.
- `text`: human-only. `effect` describes the card's own `on_play`/triggers;
  `abilities` gives each activated ability a display name and text, keyed by
  the ability id used in the script. Ability names are shown to AIs (in the
  action list, fenced); ability texts are not.

### 5.3 Keywords

`keywords.ron` entry:

```ron
(id: "counter", name: "Counter", param: None,
 text: "When attacked, strike back at the attacker with this unit's attack."),
(id: "upkeep", name: "Upkeep", param: Some("n"),
 text: "At the start of your turn, pay {n} energy."),
```

- A keyword takes at most one integer parameter in this version. The template
  fills `{n}`.
- Its script `scripts/keywords/<id>.lua` returns a table of hooks (5.5), which
  receive the parameter.
- On a card's human text, a keyword shows as its name and number only
  ("Ranged. Counter. Upkeep 1."). The GUI shows the template on hover.
- The same keyword from two sources on one unit (say, Counter on the creature
  and on its shield) applies once; the instance from the later layer (5.5)
  wins, parameter included.

### 5.4 Scripts

Every script is a Lua chunk that returns a table. Example card script:

```lua
-- scripts/cards/goblin_archer.lua
return {
  abilities = {
    aimed_shot = {
      target = "enemy_unit",
      run = function(ctx, self, target)
        ctx:damage(target, 2)
      end,
    },
  },
}
```

Example one-shot:

```lua
-- scripts/cards/drain.lua
return {
  target = "enemy_unit",
  on_play = function(ctx, self, target)
    ctx:damage(target, 3)
    ctx:heal(ctx:player(), 2)
  end,
}
```

Example keywords:

```lua
-- scripts/keywords/ranged.lua
return {
  can_attack = function(ctx, self, n, value) return value or ctx:is_ready(self) end,
  can_reach = function(ctx, self, n, target, value) return true end,
}

-- scripts/keywords/counter.lua
return {
  on_attacked = function(ctx, self, n, attacker)
    ctx:add_hit(self, attacker, ctx:attack(self))
  end,
}
```

(The exact signatures are the builder's; these show the shape.)

- **Targets** are declared, not computed, so the engine can list legal actions
  without running effects: `target` is one of `none`, `ally_unit`,
  `enemy_unit`, `any_unit`, `all_enemies` (today's `TargetKind`), plus an
  optional `filter = function(ctx, self, candidate) -> bool` that narrows it.
- **Ability costs**: activating always taps the unit. An ability may add
  `cost = { energy = N }`. Other costs are out of scope for now.
- Scripts are loaded and checked at startup: syntax, the returned table's
  shape, unknown hook names, every ability id having human text and vice
  versa, every referenced keyword existing. A broken script is a load error,
  not a battle error.

### 5.5 Hooks

Two kinds of hooks, both looked up on a unit's **sources** in a fixed order
(the layers):

1. base rules (the engine);
2. the unit's own card or monster script and its innate keywords;
3. equipment attached to it, in the order it was attached (each piece's script,
   then its keywords);
4. temporary effects on it — alteration tokens and statuses (5.7) — in the
   order they were applied.

**Rule queries** fold through the layers: the engine computes the base value,
then each source that defines the hook gets the current value and returns a
new one (`nil` keeps it). The last layer has the final word. Version-one
queries, with today's base rules:

| Query | Base answer |
|---|---|
| `can_attack(unit)` | alive, not summoning-sick, not tapped, in the front row |
| `can_reach(attacker, target)` | target is in the front row, or its side's front row is empty |
| `can_activate(unit, ability)` | not summoning-sick, not tapped, cost payable |
| `can_be_targeted(unit, source)` | true |
| `attack(unit)` / `defense(unit)` | the printed stat only (see below) |
| `damage_dealt(source, target, amount)` | amount |
| `damage_taken(target, source, amount)` | amount minus defense, at least 0 |
| `upkeep(unit)` | 0 |

Stat contributions follow the same layers *(builder-check call)*: the base is
the card's printed stat; each piece of equipment adds its bonus in layer 3, in
attach order; Attack/Defense tokens add theirs in layer 4, in the order they
were applied. A unit script that sets its own attack therefore does not wipe
out its equipment or tokens. For today's cards this gives the same sums as
now.

**Sources of effects** *(builder-check call)*: every query that takes a
`source` gets a unit id plus the card id when there is one. A unit's attack or
ability has that unit as source; a card played from hand or used from stock
(phenomenon, skill, alteration, consumable) has the player unit as source,
since the player casts it; a monster ability has the monster as source.
`ctx:damage` always goes through `damage_dealt` and then `damage_taken` (so
defense keeps reducing spell damage, as today). `can_be_targeted` applies to
attacks, cards and abilities alike.

**Events** call every source that defines the hook, in layer order, for every
affected unit in id order. Version-one events: `on_play` (a card resolves),
`on_enter` (a unit or equipment enters the field), `on_leave`, `on_turn_start`
and `on_turn_end` (of the unit's side), `on_attacked` (during attack
resolution, see below), `on_damaged`, `on_death`, plus each ability's `run`.

- **Simultaneous damage stays simultaneous** (combat §5.8). Attack resolution:
  collect declared hits; run `on_attacked` on each target, which may add more
  hits to the same batch with `ctx:add_hit` (this is how Counter works); apply
  `damage_dealt`/`damage_taken` to every hit; apply all damage at once; then
  `on_damaged`; then death checks and `on_death`.
- Effects outside attack resolution apply at once and in order, as today
  (combat §7: "one at a time in the order they arise").
- **Trigger depth limit**: an effect triggered by an effect triggered by …
  stops at depth 16 (provisional); deeper triggers are skipped and logged.
- Upkeep: the engine sums `upkeep` over the player's units at turn start and
  pays it as today (what cannot be paid takes all remaining energy).

### 5.5a Auto attack

The auto-attack plan (combat §5.7) today has Counter-specific Rust: it never
attacks a Counter unit whose strike-back would kill the attacker. *(Builder-
check call)*: the plan becomes keyword-agnostic by **trial resolution**: for
each candidate (attacker, target) it resolves that single hit on a clone of
the battle, through the same hooks, and reads the result (target killed,
attacker killed). The decisions stay the same for today's cards, so the
migration check (5.13) still holds, and a mod's own "Thorns" keyword is
avoided the same way. Trial runs cannot leak state, because scripts keep none
outside the battle (5.10).

### 5.6 Activated abilities and tapping

- A unit can have any number of activated abilities: from its own script and
  from its equipment. Keywords do not define abilities.
- They are used during the card phase (the "main phase"), as actions next to
  playing cards. Activating:
  - pays the ability's cost and **taps** the unit;
  - a tapped unit cannot activate again and cannot attack this turn (base
    rules of `can_activate` and `can_attack`). A keyword may override this
    through the same queries, e.g. "may attack after activating".
- Summoning-sick units cannot activate (like attacking).
- Units untap at the start of their side's turn.
- Legal actions: one action per (unit, ability, target). The CLI and AIs get a
  flat numbered list ("4: activate U3 Goblin Archer: Aimed Shot on U5 Slime").
  A GUI groups them: selecting a unit with one usable ability activates it,
  with several it opens a submenu.
- Monsters have abilities too, but they only use them through intents (5.8).

### 5.7 Tokens and statuses

- Today's Attack and Defense tokens stay as built-in stat tokens.
- New: a **status** is a keyword instance put on a unit by an effect, with an
  optional duration in turns (`ctx:add_status(unit, "poison", 3, {turns = 2})`).
  It sits in layer 4 and behaves exactly like a keyword. Shown on the board
  next to tokens.

### 5.8 Monsters

- `monsters.ron` keeps stats, row, keywords and target rule, and keeps the
  simple `intents` list (cycled in order, as today) for monsters without a
  script.
- A monster script may define `abilities` (same shape as cards, no tapping
  rule needed) and `next_intent = function(ctx, self) -> intent`, which
  replaces the list.
- An intent is plain data so it can be telegraphed: `{ attack = 6 }`,
  `{ token = "attack", amount = 2, to = "self" }` (today's intents), or
  `{ ability = "enrage", target = ... }`. The board shows it; an ability intent
  shows the ability's name, and an AI can read its code with `get_card`.
- **Monster attack numbers** *(builder-check call)*: an attack intent's amount
  plays the role of the monster's attack for that attack, so the hit is
  `{attack = 6}` plus Attack tokens, then `damage_dealt`/`damage_taken`, as
  today. The telegraphed number is that amount after `damage_dealt` with no
  target, recomputed whenever the board is shown, so a "Strength" status on a
  monster shows up in its intent. `MonsterDef.attack` stays the monster's
  printed attack for `attack(unit)` (used by Counter).
- Intents are chosen at the end of the enemy turn (and at battle start), as
  today, and carried out on the next enemy turn.

### 5.9 The Lua API (`ctx`)

A small, readable vocabulary. Names matter: they are what the AI reads.

- Reading: `ctx:player()`, `ctx:allies(unit)`, `ctx:enemies(unit)`,
  `ctx:row(unit)`, `ctx:hp(unit)`, `ctx:max_hp(unit)`, `ctx:attack(unit)`,
  `ctx:defense(unit)`, `ctx:has_keyword(unit, id)`, `ctx:is_ready(unit)`
  (alive, not sick, not tapped), `ctx:energy()`, `ctx:hand_size()`,
  `ctx:turn()`.
- Acting: `ctx:damage(unit, n)`, `ctx:heal(unit, n)`,
  `ctx:add_token(unit, "attack"|"defense", n)`,
  `ctx:add_status(unit, keyword, n, opts)`, `ctx:remove_status(unit, keyword)`,
  `ctx:draw(n)`, `ctx:gain_energy(n)`, `ctx:add_hit(from, to, n)` (only inside
  attack resolution).
- Randomness: `ctx:random(n)` → 1..n from the battle's seeded RNG. The only
  source of randomness.
- Per-instance memory: `ctx:get(self, key)` / `ctx:set(self, key, int)` store
  integers in the battle state (so they clone, replay and sync).
- Units are passed as plain integer ids (the `U3` of the board), not as Lua
  objects.

The API covers today's effects (damage, heal, heal player, tokens, draw,
energy). Anything else is added when a card needs it.

### 5.10 Sandbox and determinism

- **Available**: the base library without `load`, `loadfile`, `dofile`,
  `require`, `collectgarbage`, `print`, `next`, `rawset`/`rawget`/
  `rawequal`/`rawlen`, `setmetatable`/`getmetatable`; `string` without
  `string.dump`; `table`; `math` without `random`, `randomseed` and the
  transcendental functions; `utf8`. **Not available**: `io`, `os`, `package`,
  `debug`, `coroutine`.
- `pairs` is replaced by a version that visits keys in a fixed order
  (integers ascending, then strings by byte order), because Lua's own order is
  not stable across runs.
- Numbers passed to the engine must be integers; a float is a script error.
- **Scripts cannot keep state outside the battle; this is enforced, not a
  convention** *(builder-check call)*. Each script gets its own environment.
  At load time, reject any assignment to a global or to an upvalue (a local of
  an enclosing function); after loading, deep-freeze every table reachable
  from the returned table, from the environment and from its functions'
  upvalues (writes raise an error). Tables created during a hook call are
  free to change. Mutable state lives only in the battle (`ctx:set`), so the
  shared Lua state cannot leak between battles, clones or trial runs.
- Limits: an instruction budget per hook call (provisional 100 000), counted
  in Lua instructions so it is the same on every platform; exceeding it is a
  script error (below). A memory cap for the Lua state (provisional 32 MiB):
  allocation sizes differ between platforms, so hitting it is not a
  gameplay result but a fault that aborts the battle with an error.
- **Determinism target** *(builder-check call)*: the same results on every
  platform the game ships on, 32-bit and wasm included, except for the memory
  fault above.
- **Script errors at runtime** (limit hit, type error, float, bad id): the
  battle state is rolled back to just before that hook call, the hook counts
  as doing nothing (a query keeps its incoming value), and an event records
  the error. Both machines in a P2P game hit the same error, so the result is
  still deterministic.
- The Lua state holds only the loaded scripts, never battle state, so it can
  be shared between clones of a battle.

### 5.11 What an AI sees

- **Board**: everything stays inside the `<game_data>` fence.
  - Cards in hand: name, cost, kind, stats, keywords with numbers, and the
    card's own script, comments removed.
  - Units on the field: name, row, HP, attack, defense, tokens, statuses,
    tapped/summoning-sick, keyword names with numbers, equipment names.
  - Monsters: the same, plus the telegraphed intent.
  - Legal actions, including activations (5.6).
- **New tools** for the AI player (added to its spec):
  - `get_card({card})` — `card` is a unit (`U3`), a card in hand (`C2`) or a
    card id. Returns stats, keywords and the script source, comments removed;
    for a unit, also its equipment and their scripts.
  - `get_keyword({keyword})` — the keyword's parameter name and its script,
    comments removed.
- Removing comments is lexical (Lua's `--` line and `--[[ ]]` block comments,
  string literals left intact). Human text (`text`, keyword templates,
  `flavor`) is never shown to an AI.

### 5.12 What a human sees

- Card text: keyword names and numbers on one line ("Ranged. Upkeep 1."), then
  `text.effect`, then each ability as "Name: text".
- Keyword hover text: the keyword's template with its number filled in.
- The terminal CLI shows the same text. The GUI's "show code" view is for
  later; the engine only needs to expose the script source.

### 5.13 Migration

- Ranged, Counter and Upkeep become keyword scripts; `Keyword` and
  `CardKind::Creature::upkeep` leave the Rust structs.
- The 15 cards and 4 monsters move to the new format. Effects move into
  scripts; `Effect` and the effect-specific code in the engine go away.
- **No change in play**: before the migration, record battles with the random
  player for a fixed set of seeds (outcome, turns, final HP, event log); after
  it, the same seeds must give the same results. The AI player's tests must
  still pass.

## 6. Changes to existing specs

- **Combat**:
  - §5.7: the card phase also allows activating abilities; units have a tapped
    state, cleared at their side's turn start; tapped units cannot attack.
  - §5.4 and §5.8: Ranged and Counter are now defined by their keyword
    scripts; the rules they encode are unchanged.
  - §6: "what is given to an LLM about cards is structured data" becomes:
    structured data plus the card's Lua, comments removed.
  - §7: fine-grained ordering is now the layer order (5.5).
- **AI player**: two new tools, `get_card` and `get_keyword`; board text adds
  scripts for cards in hand; activations appear in the action list.

## 7. Left to the builder

- Exact Rust types, RON field names and the hook function signatures.
- How the comment remover is written, as long as strings are left intact.
- The board text layout for scripts and statuses.
- Whether the Lua state is one per process or one per battle.
- The event log format for script errors.

## 8. Open questions (decide later)

- Localization of human text (one `text` per language?).
- Should two instances of the same keyword stack (Armor 2 + Armor 1 = 3)
  instead of the later one winning?
- Mod loading: overriding or extending another mod's card or keyword.
- More hooks and API calls as the test card set needs them (summon a token,
  move rows, discard, look at the deck).
- A per-row or per-turn limit on activations if test play shows a need.
