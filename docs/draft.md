# Akashic Decarder (working title)

> English version of the original idea memo. The Japanese original is kept as
> [draft.ja.md](draft.ja.md); where the two disagree, the original wins.

## Overview

- A card game you can play with AI agents.
- The image is the manga version of Culdcept: the player fights alongside the
  creatures that are their companions.
- The player also counts as a creature placed on the field from the start, can
  wear equipment cards, and takes part in combat.
- Modes:
  - **Solo run**: a simple gauntlet like Slay the Spire.
  - **Two-player run**: the same gauntlet format, played cooperatively. At
    first the partner is an NPC driven by an agent loop built into the game
    (LLM), or an external AI agent over ACP. Online play comes later.
  - **Versus**: at first only against AI (LLM or ACP agents); online play comes
    later. Should also support three or more players.
- The run works like Slay the Spire: a small starting deck that grows with
  cards earned as rewards.
- The starting deck may be built from any (unlocked) cards, but strong cards
  are expensive and tend to be dead weight early on.
- Versus mode is undecided. Either cards are added to the deck from a reward
  side deck as the game progresses, or the starter/added split is dropped and
  it plays like a normal TCG with one deck. To give the losing side a chance to
  come back (as in Duel Masters), one idea: flip as many cards from a reward
  deck shared by all players as the damage a player took, and let them add any
  of those to their deck.
- Decks are public information. This is needed for an LLM to play on equal
  terms with humans: unlike a human, an LLM cannot memorize the card pool in
  advance, and injecting the whole pool into the prompt is possible but eats
  too much context.
- The solo mode can also be played by an AI (for debugging and test play).

## Technology

- Rust, Bevy.

## World

- Cards are fragments of something like the Akashic Records.
- The player (a "Decarder", working name) can restore the objects, living
  beings and phenomena written on cards.

### Card types

- Equipment
- Creature
- Event (what Culdcept calls spells)

> Superseded by the combat design, which splits cards into permanents
> (creature, equipment, consumable) and one-shots (alteration, phenomenon,
> skill). See
> [superpowers/specs/2026-12-17-combat-system-design.md](superpowers/specs/2026-12-17-combat-system-design.md).

### Character design

- Summoned creatures are drawn as 3D characters whose hands and feet are
  detached from the body, like Miis or Pawapuro-kun.
  - Detached limbs should make it easier to change motions per equipment.
- Buffs and debuffs are shown board-game style, e.g. dedicated tokens placed
  next to the character.

### Online play

- Online play should be serverless, over P2P.

## License

The project is open source and will be public before it is a finished product,
as an early-access card game you can play with AI. Open source matters for the
AI-agent audience: people do not want their agents touching an opaque app
(prompt injection is a real concern).

| What | License |
|---|---|
| Code, and card data (name, cost, effects) | MIT OR Apache-2.0 (the Rust and Bevy convention) |
| Illustrations, 3D models, music, flavor text, world setting, game name | All rights reserved for now; whether to open them is decided later |

- Card data lives in data files loaded at runtime, so mods can add or replace
  cards. Licensing it with the code lets mod authors modify and redistribute
  official cards freely.
- Card effects are built first from composable data parts; a scripting escape
  hatch (e.g. Rhai or WASM) can be added later if data is not expressive enough.
- Card text from mods or other players is untrusted input: what is given to an
  LLM about cards should be structured data, not free text.
- GPL-3.0-or-later with an App Store exception was considered (harder to copy),
  but rejected: being unknown is a bigger risk than being copied at this stage,
  and a permissive license is easier for contributors and the agent community.
