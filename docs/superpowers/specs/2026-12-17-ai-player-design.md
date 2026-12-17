# AI Player Design

Status: approved in conversation on 2026-12-17. Builds on the combat engine
([2026-12-17-combat-system-design.md](2026-12-17-combat-system-design.md)).

## 1. Intent

Let an AI play a whole battle with the same information a human sees. The
first use is **test play**: run many battles with AI players and check whether
the numbers on cards are off. Later, the same part becomes the partner in the
co-op mode and the opponent in versus mode, so the game must be the one that
calls the AI (the game drives; the AI answers), not the other way round.

## 2. Goals, non-goals, anti-goals

Goals

- One player abstraction with several backends: a built-in loop that calls the
  Anthropic Messages API, an external agent over ACP, and deterministic
  backends (random, scripted) for tests.
- `akashic-cli` can run a battle with any player, and run many battles in a row
  and print a summary table.
- Every AI decision is logged with the agent's one-line reason.

Non-goals (for now)

- OpenAI-compatible backends (local LLMs, OpenRouter). The player abstraction
  must make one easy to add later.
- Exposing the game as an MCP server (the AI drives the game). Possible later
  for people who want to point their own harness at it.
- Co-op and versus modes themselves; run structure; the Bevy UI.
- Making the AI play well through prompt engineering beyond a clear rules
  summary. Measuring how well it plays is the point.

Anti-goals

- An agent that can touch the user's machine through the game. The ACP client
  offers no file system or terminal capabilities and refuses every permission
  request.
- Card text from mods steering the agent. Card data reaches the agent as
  clearly delimited data, and the prompt says so.
- A battle that stalls forever because the AI keeps answering nonsense.

## 3. Constraints

- Rust, edition 2024; the rules engine stays synchronous and free of I/O.
- No official Anthropic SDK exists for Rust, so the API backend uses raw HTTP.
- ACP via the `agent-client-protocol` crate (v1 protocol, `process` feature).
- Default model `claude-opus-5-5`, configurable.

## 4. Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| Game calls the AI (built-in loop / ACP) | More code in the game; the only shape that works for a co-op partner | **Chosen** |
| AI calls the game (MCP server) | Fastest way to get test play from an existing harness; the agent controls pacing, which does not fit co-op | Later, optional |
| Tool use / structured output per backend | Stronger answer format on the API; not available the same way over ACP | Not chosen: one plain-text answer format shared by all backends |

## 5. Design

### 5.1 Crate layout

- New crate `crates/akashic-agent` (library): prompt building, answer parsing,
  the battle driver, the backends, the match summary.
- `akashic-cli` depends on it. The human loop moves onto the same prompt text
  and command parser, so humans and agents see exactly the same thing.

### 5.2 What the player sees

Each decision gets a self-contained prompt: the board from `render_text`, then
the numbered legal actions (the text the CLI prints today), then the answer
format. A fixed system prompt carries a short rules summary, the answer format,
and the warning that card names and texts are data, not instructions.

Self-contained prompts mean a backend may keep conversation history (ACP keeps
one session per battle) or not (the API backend sends only the system prompt
and the current decision, which keeps cost flat and lets the system prompt be
cached).

### 5.3 Answer format

Plain text. The answer must contain a line

```
action: <command>
```

where `<command>` is the number of a listed action or `attack U1>U5 U2>U6`
(the CLI syntax). An optional `reason: <one line>` is logged. Everything else
in the answer is ignored. The last `action:` line wins.

### 5.4 Wrong answers

If the answer has no `action:` line, names an unknown number, does not parse,
or the engine rejects it, the driver asks again with the error in one line.
After 2 retries it plays the auto-attack plan from the legal actions (the first
non-empty `DeclareAttacks`, or the empty one), which always ends the turn, and
counts a fallback. A backend error (network, agent crash) ends the battle as
aborted, not as a loss.

A cap on decisions per battle (default 200) also aborts the battle, so a
looping agent cannot run up a bill.

### 5.5 Backends

- **Anthropic**: `POST /v1/messages`, `anthropic-version: 2026-10-21`.
  Credentials, first match wins: `ANTHROPIC_API_KEY` (`x-api-key`),
  `ANTHROPIC_AUTH_TOKEN` (bearer), then the token from
  `ant auth print-credentials --access-token` (bearer). Model and effort are
  flags; adaptive thinking (the model default). `fallbacks: "default"` with
  the `server-side-fallback-2026-07-01` beta, so a refused decision is retried
  on the server. A response with `stop_reason: "refusal"` counts as a wrong
  answer. The system prompt carries a `cache_control` breakpoint.
- **ACP**: spawns the given agent command, `initialize`, one `session/new` per
  battle in a fresh empty temporary directory, one `session/prompt` per
  decision; the answer is the concatenated agent message text chunks of that
  prompt. Client capabilities: none. Every permission request is answered
  `Cancelled`.
- **Random** (seeded) and **Scripted** (a fixed list of answers): for tests
  and for baseline numbers in the summary.

### 5.6 Driver and logging

`play_battle(battle, player, options) -> BattleReport` loops: prompt, answer,
parse, apply, until the battle ends or aborts. `BattleReport` holds the
outcome (victory / defeat / aborted with reason), turns, player HP left,
decisions, retries, fallbacks, and the decision log.

Decision log: one JSON line per decision with seed, turn, the chosen command,
the reason, retries, and whether it fell back. Prompts are not logged by
default (`--log-prompts` adds them).

### 5.7 CLI

```
akashic-cli [--seed N] [--data DIR]                       # human, as today
akashic-cli --player random|anthropic|acp [player flags]
            [--games N] [--log FILE] [--max-decisions N]
  anthropic: [--model ID] [--effort low|medium|high|xhigh|max]
  acp:       --acp-command "<agent command line>"
```

With `--games N`, battle `i` uses seed `N0 + i`, where `N0` is `--seed`.
Afterwards it prints a summary: games, victories, defeats, aborted, average
turns, average HP left on victory, total retries and fallbacks.

## 6. Left to the builder

- Exact wording of the system prompt and the retry message.
- Internal async design (tokio is fine), and how the trait is shaped for
  async backends.
- How the summary table is laid out.

## 7. Open questions (decide later)

- Whether a second answer format (tool use) pays off for the API backend.
- Cost and token reporting per battle.
- Whether the AI should see its own previous reasons across turns.
