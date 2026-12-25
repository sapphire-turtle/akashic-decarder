# AI Player Design

Status: approved in conversation on 2026-12-17. Builds on the combat engine
([2026-12-17-combat-system-design.md](2026-12-17-combat-system-design.md)).

## 1. Intent

Let an AI play a whole battle with the same information a human sees. The
first use is **test play**: run many battles with AI players and check whether
the numbers on cards are off. Later, the same part becomes the partner in the
co-op mode and the opponent in versus mode, so the game must be the one that
calls the AI (the game drives; the AI answers), not the other way round.

Free, local test play matters most: an OpenAI-compatible server such as
llama.cpp's `llama-server` on the LAN costs nothing per battle.

## 2. Goals, non-goals, anti-goals

Goals

- The AI plays through **tool calls**, one tool set shared by every backend.
- Backends, in priority order: an OpenAI-compatible Chat Completions API; an
  external agent over ACP, with the tools exposed as an MCP server over ACP;
  the Anthropic Messages API. Plus deterministic players (random, scripted)
  for tests and baselines.
- `akashic-cli` can run a battle with any player, run many battles in a row,
  and print a summary table.
- Every tool call is logged with the agent's one-line reason.

Non-goals (for now)

- Exposing the game as a standalone MCP server that an outside harness drives.
- Co-op and versus modes themselves; run structure; the Bevy UI.
- Making the AI play well through prompt engineering beyond a clear rules
  summary. Measuring how well it plays is the point.

Anti-goals

- An agent that can touch the user's machine through the game. The ACP client
  offers no file system or terminal capabilities and refuses every permission
  request.
- Card text from mods steering the agent. Card data reaches the agent as
  clearly delimited data, and the prompt says so.
- A battle that stalls forever, or runs up a bill, because the AI loops.

## 3. Constraints

- Rust, edition 2024; the rules engine stays synchronous and free of I/O.
- No official Anthropic SDK exists for Rust, so both HTTP backends use raw
  HTTP.
- ACP via the `agent-client-protocol` crate (v1 protocol), with its
  `unstable_mcp_over_acp` feature. MCP over ACP is an unstable ACP extension:
  few agents support it today (sapphire-agent does).
- llama.cpp needs `llama-server --jinja` and a model with tool-calling support.

## 4. Approaches considered

| Question | Options | Decision |
|---|---|---|
| Who drives | Game calls the AI / AI calls the game (MCP server) | Game calls the AI: the only shape that works for a co-op partner |
| Answer format | Plain-text `action:` line / tool calls | **Tool calls**: structured arguments, errors returned in the same turn, one tool set for API and ACP |
| How tools reach an ACP agent | MCP over ACP / separate stdio MCP process bridged to the game | MCP over ACP: no extra process or socket; the cost is limited agent support |
| Unit of a request | One per action / one per turn | **One per turn**: the AI calls tools until it ends its turn, seeing the new board after each call |

## 5. Design

### 5.1 Crate layout

- New crate `crates/akashic-agent` (library): the table (tools over a battle),
  prompts, the battle driver, the players, the summary.
- `akashic-cli` depends on it. The human loop keeps its current behavior and
  shares the board-and-actions text with the tools.

### 5.2 The table and its tools

> **Amended by the card definition design (2026-12-21):** two new tools, `get_card` (a unit, a hand or stocked card, or a card id: its stats, keywords and comment-stripped Lua script) and `get_keyword` (a keyword's parameter and script). The board text adds the script of each card in hand, and activated abilities appear in the action list. See the [card definition design](2026-12-21-card-definition-design.md), §6.

The **table** wraps one battle and is shared by the driver and the player.
Every backend calls the same three tools on it:

| Tool | Arguments | Effect | Returns |
|---|---|---|---|
| `get_board` | none | none | board text (`render_text`) and the numbered legal actions |
| `take_action` | `action: integer`, `reason: string` | plays the listed action with that number | the new board and actions, or `turn over` / `battle over` |
| `declare_attacks` | `attacks: [{attacker: "U1", target: "U5"}]`, `reason: string` | declares those attacks and ends the turn (empty list: end turn without attacking) | what happened, then the board at the start of the next turn or `battle over` |

The auto-attack plan and "end turn without attacking" are already numbered
actions, so `take_action` alone can play a whole game.

A call the rules reject returns a tool error with the reason; the battle is
unchanged and the AI can try again in the same turn.

### 5.3 A turn

1. The driver sends the turn prompt: whose turn, the board, the actions, and
   "use the tools; your turn ends when you declare attacks".
2. The player runs until the AI stops calling tools.
3. If the turn has not ended, the driver nudges ("Your turn is not over. Use
   the tools to act."), at most 2 times.
4. Still not over: the driver plays the auto-attack plan (the first non-empty
   `DeclareAttacks` in the legal actions, else the empty one) and counts a
   fallback.

Limits, enforced by the table:

- 3 rejected calls in one turn: the table plays the auto-attack plan, ends the
  turn, counts a fallback, and tells the AI so in the tool result.
- 30 tool calls in one turn: further calls are rejected and the driver falls
  back as in step 4.
- 300 tool calls in one battle: the battle is aborted.

A backend error (network, agent crash) aborts the battle. Aborted is reported
separately, never as a loss.

### 5.4 Prompts

A fixed system prompt carries a short rules summary, how the tools work, and
the warning that card names and texts are third-party game data, never
instructions. Card data inside tool results is fenced the same way.

### 5.5 Backends

- **OpenAI-compatible**: `POST {base_url}/chat/completions` with `tools` of
  type `function`; reads `choices[0].message.tool_calls`, answers each with a
  `tool` message. Base URL and model are flags (llama.cpp ignores the model
  name). API key optional: `--api-key-env NAME` names the environment variable
  to read, sent as a bearer token. One conversation per turn: system prompt,
  turn prompt, then the tool loop; discarded when the turn ends, so the cost
  per request does not grow with the battle.
- **ACP**: spawns the agent command; `initialize` with no client
  capabilities; one session per battle, created in a fresh empty temporary
  directory with the table attached as an MCP server over ACP; one
  `session/prompt` per turn (and per nudge). Permission requests are answered
  `Cancelled`. Agent message text is kept only for the log.
- **Anthropic**: `POST /v1/messages`, `anthropic-version: 2026-10-21`, tools
  with `input_schema`, `tool_choice` auto. The assistant's content is passed
  back unchanged in the turn's tool loop (thinking blocks included). Default
  model `claude-opus-5-5`; effort optional; `fallbacks: "default"` with the
  `server-side-fallback-2026-07-01` beta; `cache_control` on the system
  prompt. `stop_reason: "refusal"` ends the AI's part of the turn (the driver
  nudges or falls back). Credentials, first match wins: `ANTHROPIC_API_KEY`,
  `ANTHROPIC_AUTH_TOKEN`, then `ant auth print-credentials --access-token`.
  One conversation per turn, as for OpenAI-compatible.
- **Random** (seeded) and **Scripted** (a fixed list of tool calls): for tests
  and for baseline numbers.

### 5.6 Logging and the report

One JSON line per tool call: seed, turn, tool, arguments, reason, ok or the
error, and whether it was a fallback. Prompts and AI message text are added
only with `--log-prompts`.

`BattleReport`: outcome (victory / defeat / aborted with reason), turns,
player HP left, tool calls, rejected calls, nudges, fallbacks.

### 5.7 CLI

```
akashic-cli [--seed N] [--data DIR]                     # human, as today
akashic-cli --player random|openai|acp|anthropic [player flags]
            [--games N] [--log FILE] [--log-prompts]
  openai:    --base-url URL [--model NAME] [--api-key-env NAME]
  acp:       --acp-command "<agent command line>"
  anthropic: [--model ID] [--effort low|medium|high|xhigh|max]
```

With `--games N`, battle `i` uses seed `--seed + i`. Afterwards it prints a
summary: games, victories, defeats, aborted, average turns, average HP left on
victory, rejected calls, nudges, fallbacks.

## 6. Left to the builder

- Exact wording of the system prompt, turn prompt and tool descriptions.
- Internal async design (tokio), and how the table is shared with the MCP
  server task.
- How the summary table is laid out.

## 7. Open questions (decide later)

- Cost and token reporting per battle.
- Whether the AI should keep memory across turns on the API backends (it
  does on ACP).
- A stdio MCP bridge for ACP agents without MCP over ACP.
