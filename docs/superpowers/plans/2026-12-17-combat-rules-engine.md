# Combat Rules Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A headless Rust library that runs one solo battle (player + creatures vs. monsters) under the rules of the combat design, plus a text CLI so humans and AI agents can play it.

**Architecture:** A Cargo workspace. `akashic-core` holds data definitions (cards, monsters, loaded from RON), and a `Battle` state machine driven by `apply(Action) -> Result<Vec<Event>, ActionError>`, with `legal_actions()` and a text renderer for AI play. All randomness comes from a seeded RNG so every battle is reproducible. `akashic-cli` is a thin stdin/stdout front end. Bevy is not touched in this plan.

**Tech Stack:** Rust 2024 edition (toolchain 1.99), `serde`, `ron`, `rand` + `rand_chacha` (latest compatible versions via `cargo add`), `thiserror`.

**Spec:** `docs/superpowers/specs/2026-12-17-combat-system-design.md`

## Global Constraints

- Workspace license: `MIT OR Apache-2.0`, with `LICENSE-MIT` and `LICENSE-APACHE` at the repo root (same layout as the user's other Rust projects, e.g. grain-id).
- Docs, comments and identifiers in English.
- `akashic-core` must not depend on Bevy or do any I/O except parsing strings handed to it.
- Same `seed` + same setup + same action sequence ⇒ identical events and state.
- Tunable numbers live in `RulesConfig`, never as literals in rules code: `hand_size = 5`, `max_energy = 3`, `front_cap = 3`, `back_cap = 3`, `stock_slots = 3` (all provisional per the spec).
- Card text given to an LLM is structured data; `flavor` text is never needed to play and is not rendered in the AI view.
- A rejected action leaves the battle state unchanged.

## Scope of this plan

In: spec §5 for a solo battle against monsters (B-type enemies), §6 text/legal-action requirements, card data loading.
Out (later plans): the berserk final boss (C-type), versus mode and 3+ sides, rewards/run structure, Bevy client, networking. The `SideId` type exists so more sides can be added, but only `PLAYER_SIDE` and `ENEMY_SIDE` are used.

## Decisions this plan makes (spec left them to the builder or was silent)

- Playing a consumable with full stock is rejected (`ActionError::StockFull`).
- Phenomena, skills, alterations and consumables ignore rows: any unit matching the card's `TargetKind` is a legal target. Rows only restrict attacks.
- `Token::Defense(n)` reduces every damage instance (attacks and effects) by `n`, minimum 0. Tokens last until the unit leaves play.
- Upkeep that cannot be fully paid takes all remaining energy; nothing else happens.
- Monster `Attack` intents pick their target at execution time by the monster's `AttackTargetRule`, obeying row rules; if no legal target exists the intent does nothing.
- If the player and the last enemy die in the same batch, the result is defeat.
- `DeclareAttacks` ends the player's turn: resolve attacks → discard hand → enemy turn → next player turn starts.
- Effects that need a unit on a card with `TargetKind::None` apply to the player unit.

## Review Focus

1. Drawing when deck and discard are both empty (everything is on the field or in stock) — draw what exists, no panic. → Task 2 test `draw_stops_when_deck_and_discard_empty`.
2. Invalid attack declarations (duplicate attacker, summoning-sick creature, non-ranged back-row unit, unreachable target, ally target) — rejected, state unchanged. → Task 4 test `invalid_declarations_are_rejected_without_change`.
3. Two attackers focusing a target that dies from the first hit — both damages land simultaneously, excess is lost, no panic on the "dead" target. → Task 4 test `focus_fire_overkill_is_lost`.
4. Card conservation: across a long random game no card instance is duplicated or lost between deck/hand/discard/field/stock. → Task 7 test `random_agents_never_break_invariants`.
5. Summoning into a full row — rejected, and never offered by `legal_actions`. → Task 3 test `summon_into_full_row_is_rejected`, Task 6 test `legal_actions_respect_row_caps`.

---

## File Structure

```
Cargo.toml                         workspace
LICENSE-MIT, LICENSE-APACHE, README.md
data/cards.ron, data/monsters.ron  sample card set (MIT OR Apache-2.0, per draft.md)
crates/akashic-core/
  src/lib.rs          re-exports
  src/config.rs       RulesConfig
  src/ids.rs          Row, SideId, UnitId, CardInstanceId
  src/data.rs         CardDef, CardKind, Effect, TargetKind, Keyword, Token, MonsterDef, Intent, ...
  src/library.rs      CardLibrary (RON loading)
  src/battle/mod.rs   Battle, BattleSetup, PlayerSetup, Phase, Outcome, accessors
  src/battle/unit.rs  Unit, UnitSource, stat math
  src/battle/zones.rs deck/hand/discard/stock, draw & reshuffle
  src/battle/play.rs  card phase (PlayCard, UseStocked, effects)
  src/battle/combat.rs targeting, attack resolution, auto plan
  src/battle/enemy.rs end of turn, enemy turn, start of turn
  src/battle/action.rs Action, AttackDecl, ActionError, legal_actions, attack_options
  src/event.rs        Event
  src/text.rs         render_text
  tests/common/mod.rs test library + setup helper
  tests/*.rs          integration tests per task
crates/akashic-cli/src/main.rs
```

---

### Task 1: Workspace, data model, card library

**Files:**
- Create: `Cargo.toml`, `LICENSE-MIT`, `LICENSE-APACHE`, `README.md`, `.gitignore` (`/target`)
- Create: `crates/akashic-core/Cargo.toml`, `src/lib.rs`, `src/config.rs`, `src/ids.rs`, `src/data.rs`, `src/library.rs`
- Test: `crates/akashic-core/tests/common/mod.rs`, `crates/akashic-core/tests/library.rs`

**Interfaces:**
- Produces:
  - `RulesConfig { hand_size: usize, max_energy: u32, front_cap: usize, back_cap: usize, stock_slots: usize }`, `impl Default` with 5/3/3/3/3; `fn row_cap(&self, Row) -> usize`.
  - `enum Row { Front, Back }`; `struct SideId(pub u8)`, `const PLAYER_SIDE: SideId = SideId(0)`, `const ENEMY_SIDE: SideId = SideId(1)`; `struct UnitId(pub u32)`; `struct CardInstanceId(pub u32)`. All `Copy, Eq, Hash, Debug, Ord`, serde.
  - `struct CardDef { id: String, name: String, cost: u32, kind: CardKind, #[serde(default)] flavor: Option<String> }`
  - `enum CardKind { Creature { attack: u32, hp: u32, #[serde(default)] keywords: Vec<Keyword>, #[serde(default)] upkeep: u32 }, Equipment { #[serde(default)] attack: i32, #[serde(default)] hp: i32, #[serde(default)] defense: u32, #[serde(default)] keywords: Vec<Keyword> }, Consumable { target: TargetKind, effects: Vec<Effect> }, Alteration { target: TargetKind, effects: Vec<Effect> }, Phenomenon { target: TargetKind, effects: Vec<Effect> }, Skill { target: TargetKind, effects: Vec<Effect> } }`; `fn is_permanent(&self) -> bool` (Creature, Equipment, Consumable).
  - `enum Keyword { Ranged, Counter }`; `enum TargetKind { None, AllyUnit, EnemyUnit, AnyUnit, AllEnemies }`; `enum Effect { Damage(u32), Heal(u32), HealPlayer(u32), AddToken(Token), Draw(u32), GainEnergy(u32) }`; `enum Token { Attack(i32), Defense(u32) }`.
  - `struct MonsterDef { id: String, name: String, hp: u32, #[serde(default)] attack: u32, row: Row, #[serde(default)] keywords: Vec<Keyword>, target_rule: AttackTargetRule, intents: Vec<Intent> }` (`attack` is used only by Counter).
  - `enum Intent { Attack { damage: u32 }, AddToken { token: Token, to: IntentTarget } }`; `enum IntentTarget { SelfUnit, AllAllies }`; `enum AttackTargetRule { First, LowestHp, PreferPlayer }`.
  - `struct CardLibrary`; `fn from_ron(cards: &str, monsters: &str) -> Result<CardLibrary, LoadError>`; `fn card(&self, id: &str) -> Option<&CardDef>`; `fn monster(&self, id: &str) -> Option<&MonsterDef>`. `LoadError` (thiserror): `Parse(String)`, `DuplicateId(String)`, `EmptyIntents(String)`.
  - Test helper `tests/common/mod.rs`: `fn library() -> Arc<CardLibrary>` from inline RON with exactly these entries, used by all later tasks:
    - cards: `spark` Phenomenon cost 1, EnemyUnit, [Damage(3)]; `blizzard` Phenomenon cost 2, AllEnemies, [Damage(2)]; `squire` Creature cost 1 atk 1 hp 2; `golem` Creature cost 2 atk 3 hp 5; `thorn` Creature cost 1 atk 2 hp 3 [Counter]; `lord` Creature cost 2 atk 6 hp 8 upkeep 1; `bow` Equipment cost 1 attack 1 [Ranged]; `shield` Equipment cost 1 defense 2; `potion` Consumable cost 1, None, [HealPlayer(5)]; `guard_up` Alteration cost 1, AllyUnit, [AddToken(Defense(2))]; `meditate` Skill cost 0, None, [GainEnergy(1), Draw(1)]; `drain` Skill cost 1, EnemyUnit, [Damage(2), HealPlayer(2)].
    - monsters: `goblin` hp 3 Front First [Attack{damage:3}]; `slime` hp 5 Front First [Attack{damage:6}]; `archer` hp 4 Back [Ranged] PreferPlayer [Attack{damage:2}]; `turtle` hp 10 attack 2 Front [Counter] LowestHp [AddToken{token:Defense(1),to:SelfUnit}, Attack{damage:4}]; `glass_turtle` hp 2 attack 2 Front [Counter] First [Attack{damage:1}].

- [ ] **Step 1: Scaffold the workspace** — root `Cargo.toml` with `[workspace] members = ["crates/*"]`, `resolver = "3"`, `[workspace.package] edition = "2024", license = "MIT OR Apache-2.0", version = "0.1.0"`. Add license files (standard texts, copyright holder "fluo10"), README (one paragraph + license section matching `docs/draft.md`). `cargo add -p akashic-core serde --features derive`, `ron`, `thiserror`, `rand`, `rand_chacha`.
- [ ] **Step 2: Write the failing tests** in `tests/library.rs`:

```rust
#[test] fn test_library_loads() {
    let lib = common::library();
    assert_eq!(lib.card("golem").unwrap().cost, 2);
    assert!(matches!(lib.monster("archer").unwrap().row, Row::Back));
}
#[test] fn duplicate_card_id_is_rejected() {
    let cards = r#"[(id:"a",name:"A",cost:0,kind:Skill(target:None,effects:[])),(id:"a",name:"A",cost:0,kind:Skill(target:None,effects:[]))]"#;
    assert!(matches!(CardLibrary::from_ron(cards, "[]"), Err(LoadError::DuplicateId(id)) if id == "a"));
}
#[test] fn monster_without_intents_is_rejected() { /* one monster with intents:[] → Err(LoadError::EmptyIntents("m")) */ }
#[test] fn default_config_matches_spec() {
    let c = RulesConfig::default();
    assert_eq!((c.hand_size, c.max_energy, c.front_cap, c.back_cap, c.stock_slots), (5, 3, 3, 3, 3));
}
```
- [ ] **Step 3: Run** `cargo test -p akashic-core --test library` — expect compile failure.
- [ ] **Step 4: Implement** the types above in `config.rs`, `ids.rs`, `data.rs`, `library.rs`; re-export from `lib.rs`. RON files are `Vec<CardDef>` / `Vec<MonsterDef>`.
- [ ] **Step 5: Run** the tests — PASS. Also `cargo clippy --all-targets -- -D warnings` clean.
- [ ] **Step 6: Commit** — `git commit -m "Add workspace, card data model and library loading"`.

---

### Task 2: Battle setup, zones, drawing

**Files:**
- Create: `src/battle/mod.rs`, `src/battle/unit.rs`, `src/battle/zones.rs`, `src/event.rs`
- Test: `tests/setup.rs`

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `struct PlayerSetup { hp: u32, max_hp: u32, attack: u32, row: Row }`
  - `struct BattleSetup { player: PlayerSetup, deck: Vec<String>, enemies: Vec<String>, config: RulesConfig, seed: u64, shuffle_deck: bool }`. With `shuffle_deck: false` the deck is drawn in list order (first entry drawn first); card instances get `CardInstanceId(i)` from their index in `deck`.
  - `Battle::new(library: Arc<CardLibrary>, setup: BattleSetup) -> Result<Battle, SetupError>`; `SetupError { UnknownCard(String), UnknownMonster(String), RowFull(Row) }`. Units: player is `UnitId(0)`, enemies `UnitId(1..)` in `enemies` order; later units take the next free id. On creation: shuffle (if enabled) with `ChaCha8Rng::seed_from_u64(seed)`, then run start-of-turn (refill energy to `max_energy`, draw to `hand_size`), each enemy telegraphs `intents[0]`.
  - Accessors: `phase(&self) -> Phase` (`enum Phase { PlayerTurn, Finished(Outcome) }`, `enum Outcome { Victory { player_hp: u32 }, Defeat }`), `energy(&self) -> u32`, `hand(&self) -> &[CardInstanceId]`, `deck_len(&self) -> usize`, `discard(&self) -> &[CardInstanceId]`, `stock(&self) -> &[CardInstanceId]`, `card_def(&self, CardInstanceId) -> &CardDef`, `units(&self) -> impl Iterator<Item = &Unit>` (ordered by id), `unit(&self, UnitId) -> Option<&Unit>`, `player_id(&self) -> UnitId`, `intent(&self, UnitId) -> Option<&Intent>`, `deck_list(&self) -> Vec<(String, usize)>` (card id → count over all instances the player owns, sorted by id; public info, no order), `config(&self) -> &RulesConfig`, `turn(&self) -> u32` (starts at 1).
  - `struct Unit { pub id: UnitId, pub side: SideId, pub row: Row, pub name: String, pub hp: u32, pub source: UnitSource, pub summoning_sick: bool, pub tokens: Vec<Token>, pub equipment: Vec<CardInstanceId>, .. }` with `fn max_hp(&self, &Battle)`-free stat methods: `attack(&self) -> u32`, `defense(&self) -> u32`, `max_hp(&self) -> u32`, `has_keyword(&self, Keyword) -> bool` (base + equipment bonuses + tokens, attack floored at 0; store equipment bonuses on the unit when equipped so no library lookup is needed). `enum UnitSource { Player, Creature(CardInstanceId), Monster(String) }`.
  - `pub(crate) fn draw(&mut self, n: usize) -> Vec<Event>`: draw one at a time; if deck empty, shuffle discard into deck with the battle RNG; if both empty, stop.
  - `enum Event { TurnStarted { turn: u32 }, Drew(CardInstanceId), Reshuffled, EnergySet(u32), IntentTelegraphed { unit: UnitId, intent: Intent } , ..}` — later tasks add variants.

- [ ] **Step 1: Write the failing tests** (`tests/setup.rs`, using `common::setup(deck: &[&str], enemies: &[&str]) -> BattleSetup` added to the helper: player hp 30/30, attack 2, row Back, default config, seed 1, `shuffle_deck: false`):

```rust
#[test] fn opening_hand_is_first_five_in_order() {
    let b = Battle::new(common::library(), common::setup(&["spark";7], &["goblin"])).unwrap();
    assert_eq!(b.hand(), &(0..5).map(CardInstanceId).collect::<Vec<_>>()[..]);
    assert_eq!((b.deck_len(), b.energy(), b.turn()), (2, 3, 1));
    assert_eq!(b.unit(UnitId(1)).unwrap().name, "goblin");
    assert!(matches!(b.intent(UnitId(1)), Some(Intent::Attack { damage: 3 })));
}
#[test] fn same_seed_same_shuffle() { /* shuffle_deck=true, 10 distinct-ish cards, two battles seed 7 → equal hand(); seed 8 differs from seed 7 for this fixture */ }
#[test] fn draw_stops_when_deck_and_discard_empty() {
    let b = Battle::new(common::library(), common::setup(&["spark";3], &["goblin"])).unwrap();
    assert_eq!(b.hand().len(), 3);
    assert_eq!(b.deck_len(), 0);
}
#[test] fn unknown_ids_and_overfull_rows_fail_setup() {
    // deck ["nope"] → Err(UnknownCard("nope")); enemies ["goblin";4] → Err(RowFull(Row::Front))
}
#[test] fn deck_list_is_counts_sorted() {
    let b = Battle::new(common::library(), common::setup(&["spark","golem","spark"], &["goblin"])).unwrap();
    assert_eq!(b.deck_list(), vec![("golem".into(),1),("spark".into(),2)]);
}
```
- [ ] **Step 2: Run** `cargo test -p akashic-core --test setup` — FAIL (no `Battle`).
- [ ] **Step 3: Implement** `Battle::new`, zones, `draw`, accessors, `Unit` stat methods.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** — `"Add battle setup, zones and drawing"`.

---

### Task 3: Card phase — playing cards

**Files:**
- Create: `src/battle/play.rs`, `src/battle/action.rs`
- Modify: `src/event.rs`, `src/battle/mod.rs`
- Test: `tests/play.rs`

**Interfaces:**
- Consumes: Task 2.
- Produces:
  - `enum Action { PlayCard { card: CardInstanceId, row: Option<Row>, target: Option<UnitId> }, UseStocked { slot: usize, target: Option<UnitId> }, DeclareAttacks(Vec<AttackDecl>) }`; `struct AttackDecl { attacker: UnitId, target: UnitId }`.
  - `Battle::apply(&mut self, action: Action) -> Result<Vec<Event>, ActionError>`. In this task `DeclareAttacks` returns `Err(ActionError::NotImplemented)` — remove that variant in Task 4.
  - `enum ActionError { BattleOver, NotInHand, NotEnoughEnergy, RowRequired, RowFull, TargetRequired, InvalidTarget, StockFull, EmptyStockSlot, InvalidAttacker(UnitId), DuplicateAttacker(UnitId), UnreachableTarget { attacker: UnitId, target: UnitId } }`.
  - Rules per kind (pay `cost` first; any error ⇒ no change):
    - Creature: `row` required; summoned unit gets `summoning_sick = true`; card leaves hand to the field.
    - Equipment: `target` = an allied unit (player or creature); bonuses apply immediately (hp bonus raises max and current hp); card stays attached until the unit dies.
    - Consumable: goes to stock (`StockFull` if `stock.len() == stock_slots`). `UseStocked` costs no energy, applies effects, moves card to discard.
    - Alteration / Phenomenon / Skill: validate target by `TargetKind` (rows ignored), apply effects in order, move card to discard.
    - `pub(crate) fn deal_damage(&mut self, target: UnitId, amount: u32) -> Vec<Event>` (applies defense, returns `Damaged`), `pub(crate) fn remove_dead(&mut self) -> Vec<Event>` (hp 0 ⇒ `Died`; creature card + its equipment to discard; monster removed; player death ⇒ `Finished(Defeat)`), `pub(crate) fn check_victory(&mut self)` (no enemy units ⇒ `Finished(Victory { player_hp })`). Effects resolve fully, then `remove_dead`, then victory check.
  - New events: `CardPlayed { card, by: SideId }`, `Summoned { unit: UnitId, row: Row }`, `Equipped { card, unit }`, `Stocked { card, slot }`, `Damaged { unit, amount }`, `Healed { unit, amount }`, `TokenAdded { unit, token }`, `EnergyGained(u32)`, `Died { unit }`, `BattleEnded(Outcome)`.

- [ ] **Step 1: Write the failing tests** (`tests/play.rs`):

```rust
// helper in test: fn battle(deck, enemies) -> Battle
#[test] fn summon_costs_energy_and_is_summoning_sick() {
    let mut b = battle(&["golem","squire","squire","squire","squire"], &["slime"]);
    b.apply(Action::PlayCard { card: CardInstanceId(0), row: Some(Row::Front), target: None }).unwrap();
    assert_eq!(b.energy(), 1);
    let g = b.units().find(|u| u.name == "golem").unwrap();
    assert!(g.summoning_sick && g.row == Row::Front && g.side == PLAYER_SIDE);
}
#[test] fn summon_into_full_row_is_rejected() {
    // config.max_energy = 10; front_cap stays 3; player starts Front (occupies a slot);
    // play squire Front twice OK, third → Err(RowFull), energy and hand unchanged by the failed call
}
#[test] fn not_enough_energy_is_rejected() { /* golem, golem: second → Err(NotEnoughEnergy), hand still holds CardInstanceId(1) */ }
#[test] fn spark_kills_goblin_and_wins() {
    let mut b = battle(&["spark";5], &["goblin"]);
    let ev = b.apply(Action::PlayCard { card: CardInstanceId(0), row: None, target: Some(UnitId(1)) }).unwrap();
    assert!(ev.contains(&Event::Died { unit: UnitId(1) }));
    assert_eq!(b.phase(), Phase::Finished(Outcome::Victory { player_hp: 30 }));
    assert_eq!(b.apply(Action::PlayCard { card: CardInstanceId(1), row: None, target: Some(UnitId(1)) }), Err(ActionError::BattleOver));
}
#[test] fn spark_ignores_rows() { /* enemies goblin(front), archer(back): spark on UnitId(2) is Ok */ }
#[test] fn bow_grants_ranged_and_attack() { /* play bow on player: player.attack()==3, has_keyword(Ranged) */ }
#[test] fn defense_from_equipment_and_tokens() { /* shield on player → player.defense()==2; guard_up on own squire → squire.defense()==2 */ }
#[test] fn consumable_goes_to_stock_then_heals_for_free() {
    // player hp set to 20 via PlayerSetup; play potion → stock()==[id], energy 2; UseStocked{slot:0} → hp 25, energy 2, discard contains id
}
#[test] fn stock_full_is_rejected() { /* stock_slots = 1, two potions: second → Err(StockFull) */ }
#[test] fn meditate_gains_energy_and_draws() { /* deck: meditate + 5 sparks: after play energy 4, hand len 5 (4 left + 1 drawn) */ }
#[test] fn invalid_target_kind_is_rejected() { /* guard_up on enemy → Err(InvalidTarget); spark with target None → Err(TargetRequired) */ }
```
- [ ] **Step 2: Run** `cargo test -p akashic-core --test play` — FAIL.
- [ ] **Step 3: Implement** `apply` dispatch and `play.rs`. Validate everything before mutating.
- [ ] **Step 4: Run** — PASS; earlier tests still pass.
- [ ] **Step 5: Commit** — `"Add card phase: summon, equip, stock and one-shot effects"`.

---

### Task 4: Battle phase — targeting, simultaneous resolution, auto-attack

**Files:**
- Create: `src/battle/combat.rs`
- Modify: `src/battle/action.rs`, `src/battle/play.rs` (route `DeclareAttacks`)
- Test: `tests/combat.rs`

**Interfaces:**
- Consumes: Task 3 (`deal_damage`, `remove_dead`, `check_victory`).
- Produces:
  - `fn can_attack(&self, unit: UnitId) -> bool`: alive, not summoning-sick, and (`row == Front` or has `Ranged`).
  - `fn attackable_targets(&self, attacker: UnitId) -> Vec<UnitId>`: units of the opposing side in its front row; plus its back row if the opposing front row is empty **or** the attacker has `Ranged`. Ordered by id. Used for both sides.
  - `fn attack_options(&self) -> Vec<(UnitId, Vec<UnitId>)>`: every player-side unit with `can_attack`, with its targets (non-empty only).
  - `fn auto_attack_plan(&self) -> Vec<AttackDecl>`: every option gets a target; requirement: no declared damage is wasted on a target already killed by earlier assignments when another target is available. Suggested greedy: attackers by attack desc; pick the target it kills with least excess, else the target with lowest remaining hp.
  - `pub(crate) fn resolve_attacks(&mut self, hits: Vec<(UnitId, UnitId, u32)>) -> Vec<Event>` (attacker, target, damage): compute all damage plus Counter damage (target with `Counter` deals its `attack()` to the attacker), apply all at once, then `remove_dead`, then victory check. Shared with the enemy turn.
  - `DeclareAttacks(decls)`: validate (each attacker `can_attack`, appears once, target in `attackable_targets`), resolve with `attacker.attack()`, then call `end_player_turn()` (Task 5; until then a stub that returns no events).
  - New event: `Attacked { attacker, target, damage }` (emitted before the `Damaged` events of the batch).

- [ ] **Step 1: Write the failing tests** (`tests/combat.rs`; helper sets `max_energy = 10`. To get creatures that can attack before Task 5 exists, add `#[doc(hidden)] pub fn debug_clear_summoning_sickness(&mut self)` to `Battle` and call it after summoning; it stays as a test aid):

```rust
#[test] fn back_row_non_ranged_cannot_attack() {
    let b = battle(&["spark";5], &["goblin"]); // player in Back
    assert!(!b.can_attack(b.player_id()));
    assert!(b.attack_options().is_empty());
}
#[test] fn front_row_shields_back_row_until_empty() {
    // player Front, enemies goblin(1, front) + archer(2, back)
    assert_eq!(b.attackable_targets(b.player_id()), vec![UnitId(1)]);
    // kill goblin with spark → targets == [UnitId(2)]
}
#[test] fn ranged_reaches_back_row() { /* player Back + bow → can_attack and targets == [goblin, archer] */ }
#[test] fn summoning_sick_creature_cannot_attack() { /* summon golem Front; attack_options has no golem */ }
#[test] fn focus_fire_overkill_is_lost() {
    // two golems (atk 3) Front, not sick; enemies goblin(hp3) + slime(hp5)
    // declare both golems → goblin: goblin dies, slime hp stays 5, events contain two Attacked
}
#[test] fn damage_is_simultaneous_with_counter() {
    // golem attacks turtle(Counter, attack 2): turtle hp 7, golem hp 3, in one apply
}
#[test] fn invalid_declarations_are_rejected_without_change() {
    // for each: duplicate attacker, sick creature, back-row non-ranged player, ally as target,
    // target not reachable (archer behind goblin): Err(..) and a snapshot of every unit's hp/row + hand + energy is unchanged
}
#[test] fn auto_plan_avoids_overkill() {
    // golems atk 3 ×2 vs goblin(3) + slime(5): plan targets are distinct
}
```
- [ ] **Step 2: Run** `cargo test -p akashic-core --test combat` — FAIL.
- [ ] **Step 3: Implement** `combat.rs`.
- [ ] **Step 4: Run** — PASS, all tests.
- [ ] **Step 5: Commit** — `"Add attack declaration, simultaneous resolution and auto-attack"`.

---

### Task 5: End of turn, enemy turn, next turn

**Files:**
- Create: `src/battle/enemy.rs`
- Modify: `src/battle/combat.rs` (replace the stub), `src/event.rs`
- Test: `tests/turns.rs`

**Interfaces:**
- Consumes: Task 4 (`resolve_attacks`, `attackable_targets`).
- Produces:
  - `pub(crate) fn end_player_turn(&mut self) -> Vec<Event>`, in order, stopping as soon as the battle is finished:
    1. Discard the whole hand.
    2. Enemy turn: for each living monster (by id) take its current intent. `AddToken` intents apply first, in id order. Then all `Attack` intents are collected — target chosen by `AttackTargetRule` among `attackable_targets(monster)` (`First` = lowest id, `LowestHp` = lowest hp then lowest id, `PreferPlayer` = player if reachable else `First`), damage = `damage` + Attack tokens — and resolved as one batch with `resolve_attacks`. Monsters in the back row without `Ranged` have no targets and skip.
    3. Each surviving monster advances to the next intent (cyclic) and emits `IntentTelegraphed`.
    4. Start of player turn: `turn += 1`, clear `summoning_sick` on player-side units, set energy to `max_energy`, pay upkeep (sum of `upkeep` of player-side creatures; take `min(energy, upkeep)`), draw up to `hand_size`.
  - New events: `HandDiscarded(Vec<CardInstanceId>)`, `UpkeepPaid(u32)`.

- [ ] **Step 1: Write the failing tests** (`tests/turns.rs`):

```rust
#[test] fn hand_is_discarded_and_redrawn() { /* 10 sparks; DeclareAttacks([]) → turn 2, hand == ids 5..10, discard has 0..5 */ }
#[test] fn goblin_hits_exposed_player() { /* player Back, no creatures: after DeclareAttacks([]) player hp == 27 */ }
#[test] fn front_creature_protects_player() {
    // summon golem Front; end turn: slime (First rule, 6 dmg) hits golem (hp 5) → golem dies, its card is in discard, player hp 30
}
#[test] fn archer_prefers_player_over_front() { /* golem Front, enemies archer: player hp 28, golem hp 5 */ }
#[test] fn turtle_cycles_intents() { /* turn1 intent AddToken, after round turtle.defense()==1 and intent is Attack{4}; after next round intent AddToken again */ }
#[test] fn defense_reduces_effect_damage() { /* after one round turtle has Defense(1): spark on it → hp 10 - 2 = 8 */ }
#[test] fn upkeep_reduces_energy() { /* max_energy 3: play lord (cost 2); end turn; energy == 2 */ }
#[test] fn player_death_is_defeat_even_if_enemies_die() {
    // player hp 2, Front, attack 2.
    // enemy: "glass_turtle" (hp 2, Counter, attack 2, Front, [Attack{damage:1}]) — add it to tests/common library():
    // player attacks it → both die in the same batch → Phase::Finished(Outcome::Defeat)
    // and any further apply → Err(ActionError::BattleOver)
}
#[test] fn summoning_sickness_clears_next_turn() { /* golem summoned turn 1, can_attack false; after round true */ }
```
- [ ] **Step 2: Run** `cargo test -p akashic-core --test turns` — FAIL.
- [ ] **Step 3: Implement** `enemy.rs`; drop `debug_clear_summoning_sickness` from Task 4 tests if they can use a full round instead (keep it if not).
- [ ] **Step 4: Run** — PASS, all tests.
- [ ] **Step 5: Commit** — `"Add end of turn, monster intents and turn cycle"`.

---

### Task 6: Legal actions and text rendering

**Files:**
- Modify: `src/battle/action.rs`
- Create: `src/text.rs`
- Test: `tests/ai_view.rs`

**Interfaces:**
- Consumes: Tasks 3–5.
- Produces:
  - `fn legal_actions(&self) -> Vec<Action>`: empty when finished. Otherwise every `PlayCard` that `apply` would accept (each card × each non-full row for creatures × each valid target), every `UseStocked` with each valid target, plus exactly two `DeclareAttacks`: `auto_attack_plan()` and `vec![]` (if the plan is empty, only one). Custom declarations are built from `attack_options()`. Contract test: every returned action is accepted by `apply` on a clone.
  - `Battle: Clone`.
  - `pub fn render_text(battle: &Battle) -> String` — a compact, stable, line-oriented view for LLMs. Required content (exact layout is the builder's): turn and energy as `Energy: {cur}/{max}`; per side, per row, each unit as `[U{id}] {name} HP {hp}/{max} ATK {atk}` plus `DEF n`, keywords, tokens, `(summoning sick)`; enemy intent as `intent: attack {n}` / `intent: {token} to {self|all allies}`; hand as `[C{id}] {name} (cost {n}): {kind summary}` where the kind summary is derived from structured data (stats/effects), never from `flavor`; stock; deck count, discard count, and `deck_list()`; on finish, the outcome.

- [ ] **Step 1: Write the failing tests** (`tests/ai_view.rs`):

```rust
#[test] fn legal_actions_are_all_accepted() {
    // fixture with golem, spark, bow, potion, guard_up in hand, enemies goblin+archer, max_energy 10
    for a in b.legal_actions() { assert!(b.clone().apply(a.clone()).is_ok(), "{a:?}"); }
}
#[test] fn legal_actions_respect_row_caps() {
    // front_cap 1, player Front: no PlayCard golem with row Some(Front) in legal_actions
}
#[test] fn finished_battle_has_no_actions() { /* spark kills lone goblin → legal_actions().is_empty() */ }
#[test] fn render_shows_state_but_not_flavor() {
    // add a card with flavor "SECRET-FLAVOR" to a test-local library
    let t = render_text(&b);
    for s in ["Energy: 3/3", "[U1] goblin HP 3/3", "intent: attack 3", "[C0] spark (cost 1)"] { assert!(t.contains(s), "{s}\n{t}"); }
    assert!(!t.contains("SECRET-FLAVOR"));
}
#[test] fn render_hides_deck_order() { /* two battles, same multiset, different shuffle seeds → identical "Deck list" line */ }
```
- [ ] **Step 2: Run** `cargo test -p akashic-core --test ai_view` — FAIL.
- [ ] **Step 3: Implement** `legal_actions` (reuse the validators from Tasks 3–4; do not duplicate rules) and `render_text`.
- [ ] **Step 4: Run** — PASS, all tests.
- [ ] **Step 5: Commit** — `"Add legal action enumeration and text view for AI play"`.

---

### Task 7: Sample card set, CLI, random-agent soak test

**Files:**
- Create: `data/cards.ron`, `data/monsters.ron`, `crates/akashic-cli/Cargo.toml`, `crates/akashic-cli/src/main.rs`
- Test: `crates/akashic-core/tests/soak.rs`, `crates/akashic-cli/tests/smoke.rs`

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `data/*.ron`: a playable sample set — at least 3 creatures, 2 equipment (one bow), 2 consumables, 2 alterations, 2 phenomena, 2 skills, 4 monsters including one Ranged and one with Counter. Names and numbers are placeholders.
  - `akashic-cli [--seed N] [--data DIR]` (defaults: seed 0, `data`): builds a fixed sample battle (10-card deck, 2 monsters; deck and encounter listed as consts at the top of `main.rs`), then loops: print `render_text`, print `legal_actions` numbered from 0, read a line. Input: a number selects that action; `attack U1>U5 U2>U6` declares custom attacks; `quit` exits. Invalid input or a rejected action prints the error and re-prompts. Exits 0 when the battle finishes, after printing the outcome. Parse args with `std::env::args` (no clap).

- [ ] **Step 1: Write the failing tests**:

```rust
// crates/akashic-core/tests/soak.rs — loads ../../data/*.ron via include_str!
#[test] fn random_agents_never_break_invariants() {
    for seed in 0..200 {
        // battle from the sample data, shuffle on, seed; agent RNG ChaCha8Rng::seed_from_u64(seed + 10_000)
        // loop up to 300 actions: pick a random legal action, apply must be Ok
        // after each apply assert:
        //  - every unit hp <= max_hp
        //  - per side and row, unit count <= row_cap
        //  - hand.len() <= hand_size, stock.len() <= stock_slots
        //  - card conservation: deck + hand + discard + stock + creature cards on field + attached equipment == deck size, no id twice
        // battles that hit the cap are fine; count finished ones and assert at least one Victory and one Defeat over all seeds
    }
}
// crates/akashic-cli/tests/smoke.rs
#[test] fn cli_plays_to_completion_with_auto_actions() {
    // run the binary (env!("CARGO_BIN_EXE_akashic-cli")) with --seed 1 --data <repo>/data,
    // feed "0\n" × 500 on stdin; expect exit status 0 and stdout containing "Victory" or "Defeat"
}
```
- [ ] **Step 2: Run** `cargo test --workspace` — FAIL.
- [ ] **Step 3: Implement** the data files and CLI. If the soak test cannot produce both outcomes, adjust sample numbers, not the test.
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` — all PASS/clean. Play one game by hand with `cargo run -p akashic-cli -- --seed 3` to check the text reads well.
- [ ] **Step 5: Commit** — `"Add sample cards, text CLI and random-agent soak test"`.
