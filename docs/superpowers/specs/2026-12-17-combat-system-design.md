# Combat System Design

- Date: 2026-12-17
- Scope: the rules of a single battle in Akashic Decarder (working title)
- Related: [docs/draft.md](../../draft.md) (overall game concept)

## 1. Intent

Build battles where the player (a Decarder) fights shoulder to shoulder with
creatures restored from cards, as in the manga version of Culdcept. The manga
is the source for the world and the look of combat only; its rules (board,
territory) are not carried over.

The core joy of the game is **"the moment your partner shines"**:

- a reward drops that meshes with your starting deck;
- a favorite card you put in your starting deck carries the fight through
  synergy with cards picked up along the way.

### Balance stance

Aim for Slay the Spire–level tight balance. The reason is practical: the
developer will test-play over and over, and a game that gets boring fast turns
that into a chore. Small decisions, such as which target to attack, must matter.

## 2. Goals, non-goals, anti-goals

### Goals

- One set of combat rules shared by the solo run, co-op and versus (including
  three or more players).
- LLM and ACP agents can play on equal terms with humans:
  - the board can be expressed as text;
  - legal actions can be enumerated;
  - a single action never gets too large.
- An AI can test-play the solo mode.

### Non-goals (out of scope here)

- Details of rewards, map and run structure
- Rules specific to versus mode (e.g. the comeback reward deck)
- Networking
- Presentation and animation
- Concrete card numbers

### Long-term goals (not built now, but the rules must leave room)

- Player jobs/backgrounds
  - e.g. a mage boosts phenomena, a warrior has higher base attack, a conjurer
    has a bigger hand
  - expressed as modifiers to the player's parameters and starting row
- Room for edgy builds, e.g. no creatures at all, only equipment and
  alterations stacked on the player, that can win when they click

### Anti-goals (failure even if it technically works)

- The starting deck alone is enough to win. The starting deck is character
  creation (choosing partners), not a place for competitive optimization.
- Target choice does not matter. If focusing fire to finish off a dangerous
  enemy is not a real decision, the design has failed.
- The game only works with a home-made decision AI.

## 3. Constraints

- Implemented in Rust and Bevy.
- No home-made opponent AI. The only "thinking" opponents are humans and
  LLM/ACP agents; everything else follows fixed patterns.
- Deck lists are public. Hands and deck order are hidden.
- Starting decks are about 10 cards; hand size is 5.
- Energy per turn starts at a provisional 3 (the starting value may change
  with balance tuning). Avoid large energy pools, which make management and
  tuning harder.

## 4. Approaches considered

| Question | Options | Chosen | Why |
|---|---|---|---|
| Solo-mode enemies | A. Enemy septers playing by the same rules / B. Slay the Spire–style monsters with telegraphed intents / C. Septers with a fixed-order deck that telegraphs the next card | B by default, C only for the final boss | A needs a home-made AI, which is too much. C plays by different rules from the player; the justification is that the boss has "gone berserk", so it is limited to the special final boss |
| Positioning | None (guard keywords) / front and back rows / lanes | Two rows, front and back | It is the manga's picture: creatures in front, the septer supporting from behind. Gives the player's presence on the field meaning. Works with three or more players |
| Rows at battle start | Chosen before battle / fixed by the first summon | Chosen before battle, plus "if the front row is empty, the back row is exposed" | One rule covers both the opening and a wiped-out front row. Ties into a future job's starting row |
| Who decides creature actions | The player / automatic / a mix | The player, with an auto-attack button | Under tight balance, target choice matters. When any target would do, one button handles it |
| Back-row attacks | None / front row only / reduced power | None, except units with Ranged | "Protected but cannot hit" makes placement a decision every turn |
| Resource | Grows within a battle (Hearthstone) / fixed per turn, grows over the run (Slay the Spire) | Slay the Spire style | "Heavy cards are dead early" refers to early in the run. Connects naturally to a starting-deck cost cap |
| Upkeep | For all creatures / an ability of some cards | A drawback ability of a few top-tier cards (e.g. the elemental lords) | With 3 energy, universal upkeep means three weak creatures use up the whole turn |
| Permanents leaving play | To discard / exiled for the battle / a holding area that returns next turn | To discard (consumables too) | One destination is easier to understand. Recycling cheap creatures is held in check by summoning sickness |
| Stocking a consumable | Free / costs energy | Costs energy | If free, the stock slots become a second hand that costs 0 energy |
| Units on the field | Per-row cap / no cap | Per-row cap (3 front, 3 back), designed to be raised later | Keeps the 3D layout and the LLM's board text readable; eventually token-flood combos should be fun, so the cap must be easy to loosen |

## 5. Rules

### 5.1 Terms

- **Unit**: a participant on the field: the player, allied creatures, enemy
  monsters, enemy septers. Every unit has HP and attack and is in either the
  front row or the back row.
- **Side**: who a unit belongs to. Solo mode has two sides, allies and enemies.
  Versus mode has one side per player.
- **Controller**: who decides a side's actions: a human, an LLM/ACP agent, a
  behavior pattern (monsters) or a berserk boss (fixed-order deck). The rules
  must work without knowing which kind of controller it is.

### 5.2 Card categories

| Category | Type | Description |
|---|---|---|
| Permanent (stays on the field) | Creature | Summoned into the front or back row |
| | Equipment | Attached to a creature or the player (e.g. a bow grants Ranged) |
| | Consumable | Bombs, potions, etc. Playing it from hand costs energy and puts it in a stock slot. From the stock it can be used at any time during your turn without paying energy |
| One-shot (used up) | Alteration | Buff or debuff on a permanent. The effect stays as a token next to the target |
| | Phenomenon | Attack magic based on natural phenomena: Thunderbolt, Blizzard, etc. |
| | Skill | The player reenacts a technique or secret art recorded on the card (e.g. Drain, Meditate). Close to Slay the Spire cards |

- All category names are provisional.
- A consumable's strengths: it carries over between turns, and using it from
  the stock costs no energy (the energy is prepaid when stocking it). Its
  weakness: while stocked it does not return to the deck, so it cycles slowly.
- A consumable and a one-shot with the same effect (e.g. Potion vs. Heal) are
  differentiated by their numbers.
- Skills are performed by the player by default. This lines up with future
  jobs (mage boosts phenomena, warrior/monk boosts skills, self-buff builds
  focus equipment and alterations on the player).

### 5.3 Rows

- Each unit is in the front row or the back row.
- The player's starting row is chosen before the battle; the default is the
  back row.
- A creature's row is chosen when it is summoned.
- **A side with no units in its front row has an exposed back row**: its
  back-row units can then be targeted by normal attacks.
- There is no action to change rows in the first version.
- **Cap per side: 3 units in the front row and 3 in the back row
  (provisional).** The player takes a slot. A creature cannot be summoned into
  a full row.
  - The cap is meant to be loosened a lot later, so that combos that flood the
    board with tokens become fun. Treat the cap as a setting, not a hard-coded
    constant, and make the board display and text format handle a variable
    number of units.

### 5.4 Ranged

> **Amended by the card definition design (2026-12-21):** Ranged is now defined by its keyword script (`data/scripts/keywords/ranged.lua`, the `can_attack` and `can_reach` queries); the rule below is unchanged. See the [card definition design](2026-12-21-card-definition-design.md), §6.

- Ranged is an ability. It can be gained later through equipment (a bow,
  etc.); some creatures may have it innately.
- A unit with Ranged can attack from the back row.
- Ranged attacks can target the enemy back row whether or not the enemy front
  row is occupied.
- Ranged is strong, so three tuning knobs are prepared:
  - Ranged works only while the unit is in the back row.
  - Bows have modest attack.
  - Enemies also field Ranged units.

  Which knobs to use, and the numbers, are decided by test play.

### 5.5 Resources

- Energy refills to its maximum at the start of your turn.
- The maximum starts at 3 (provisional; may change with tuning) and grows over
  the run. How it grows (level-ups, rewards, etc.) is out of scope.
- Upkeep exists only as an ability of some cards. It is paid out of energy at
  the start of the turn.
- The starting deck may have a total cost cap if needed. The value is set by
  tuning.

### 5.6 Card zones

- Five zones: deck, hand, discard, field (units and equipment), and stock
  (consumables).
- When a draw is needed and the deck is empty, shuffle the discard into a new
  deck.
- Permanents that leave the field go to the discard: defeated creatures,
  broken equipment, used consumables.
- When a creature is defeated, its equipment also goes to the discard.
- Stock has 3 slots (provisional). What happens when a consumable is played
  with full stock is left to the builder (§7).

### 5.7 Battle flow

> **Amended by the card definition design (2026-12-21):** the card phase also allows activating abilities. Units have a tapped state, cleared at the start of their side's turn; activating an ability taps the unit, and a tapped unit cannot attack unless a keyword allows it. See the [card definition design](2026-12-21-card-definition-design.md), §6.

**Battle start**

1. Place the player in the chosen row.
2. Shuffle the deck and draw 5.
3. Enemies telegraph their first actions.

**Your turn**

1. **Start of turn**
   - Refill energy to its maximum.
   - Pay upkeep.
   - Draw up to 5 cards in hand.
2. **Card phase**
   - Play cards in any order by paying energy.
   - Consumables in stock can be used during this phase.
3. **Battle phase**
   - Units that can attack: units in the front row, and back-row units with
     Ranged.
   - Each unit that can attack declares a target. A unit with no declaration
     does not attack.
   - **Creatures summoned this turn cannot attack.**
   - The auto-attack button assigns targets so as to avoid wasted damage
     (overkill).
   - Once the declaration is confirmed, damage resolves in one batch (5.8).
4. **End of turn**
   - Discard the rest of your hand.

**Enemy turn**

- Monsters carry out their telegraphed actions, then telegraph the next ones.
- The final boss has a public deck and hand, and plays cards in a fixed order
  (because it has gone berserk).
- Enemy attacks follow the same row rules (5.3).

### 5.8 Damage resolution

> **Amended by the card definition design (2026-12-21):** Counter is now defined by its keyword script (`data/scripts/keywords/counter.lua`, the `on_attacked` event adding a hit); the rule below is unchanged. See the [card definition design](2026-12-21-card-definition-design.md), §6.

- All declared attack damage is applied **simultaneously**; deaths are checked
  afterwards.
  - The order of attacks never changes the result.
- Damage beyond what is needed to defeat a target is lost.
- There is no counterattack, except from units with a Counter ability.
- The human UI animates attacks one at a time; AIs get the result in one
  batch. Animation order has no effect on the rules.
- Damage on creatures stays for the rest of the battle unless healed.
- The first version has no equivalent of Slay the Spire's Block. Defense comes
  from row placement and from defense tokens granted by equipment and
  alterations.

### 5.9 Victory, defeat, and after the battle

- You win when every enemy unit is defeated, and move on to rewards (out of
  scope).
- You lose when the player's HP reaches 0.
- The player's HP carries over to the next battle.
- Creature, equipment and consumable cards return to the deck after the
  battle. A creature is summoned at full HP in the next battle.
- In versus mode, a side whose player reaches 0 HP is eliminated. What happens
  to an eliminated side's field with three or more players is out of scope.

## 6. Requirements for AI play

> **Amended by the card definition design (2026-12-21):** "what is given to an LLM about cards is structured data" becomes: structured data plus the card's Lua script, with comments removed. Human card text is never shown to an AI. See the [card definition design](2026-12-21-card-definition-design.md), §6.

- The whole board can be rendered as text: each side's units, rows, HP,
  tokens, the visible part of hands, deck lists, enemy intents.
- Legal actions can be enumerated for each phase.
- An attack declaration is a single action carrying the whole mapping
  "attacking unit → target", so the number of choices does not explode.
- The rules live in a headless Rust library separate from Bevy. With a fixed
  random seed, every result is reproducible: used for AI test play, replays,
  and future P2P synchronization.
- Card data is loaded from data files (see the License section of
  [draft.md](../../draft.md)). What is given to an LLM about cards is
  structured data; free text from mod cards is untrusted.

## 7. Left to the builder

> **Amended by the card definition design (2026-12-21):** fine-grained ordering is now the layer order of the card definition design (§5.5). See the [card definition design](2026-12-21-card-definition-design.md), §6.

- What happens when a consumable is played with full stock (cannot play,
  discard and replace, etc.).
- The exact algorithm for auto-attack; avoiding overkill is the only
  requirement.
- How monster intents are represented, and the data format of behavior
  patterns.
- The text format of the board.
- Fine-grained ordering of abilities and token effects (e.g. several effects
  triggering at once). In the first version, resolving effects one at a time
  in the order they arise is enough.

## 8. Open questions (decide later)

- Which of the three Ranged tuning knobs (5.4) to adopt.
- Whether to add an action to change rows.
- The value of the starting-deck cost cap.
- Details of the final boss battle (how its deck and hand are shown, how many
  cards it draws).
- In versus mode (including three or more players): turn order, and how a
  side chooses which side to attack.
