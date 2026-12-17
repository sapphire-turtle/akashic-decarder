# Akashic Decarder (working title)

A card game you can play with AI agents: fight alongside the creatures you
restore from fragments of the Akashic Records. This repository currently holds
the headless combat rules engine (`crates/akashic-core`), AI players
(`crates/akashic-agent`) and a text CLI (`crates/akashic-cli`). See [docs/draft.md](docs/draft.md) for the concept and
[docs/superpowers/specs](docs/superpowers/specs) for designs.

## Play in the terminal

```sh
cargo run -p akashic-cli -- --seed 3
```

Type the number of an action, `attack U1>U5 U2>U6` to choose attack targets
yourself, or `quit`.

## Let an AI play

An AI plays through three tools (`get_board`, `take_action`,
`declare_attacks`), one turn at a time. `--games N` plays N battles with seeds
`--seed`, `--seed + 1`, ... and prints a summary; `--log FILE` writes one JSON
line per tool call (add `--log-prompts` for the prompts too).

```sh
# Baseline: random legal actions
cargo run -p akashic-cli -- --player random --games 100

# OpenAI-compatible server, e.g. llama.cpp on your LAN (free).
# Start it with tool calling enabled: llama-server --jinja -m <model.gguf>
cargo run -p akashic-cli -- --player openai --base-url http://<host>:8080/v1 --games 10
#   add --api-key-env NAME to send the key in $NAME, --model NAME to pick a model

# An ACP agent. The tools reach it as an MCP server over ACP, an unstable ACP
# extension the agent must support (sapphire-agent does).
cargo run -p akashic-cli -- --player acp --acp-command "sapphire-agent acp"

# Anthropic API (billed per request; default model claude-opus-5-5)
ant auth login   # or set ANTHROPIC_API_KEY
cargo run -p akashic-cli -- --player anthropic --games 3
```

The agent gets no file system or terminal access through the game, and every
permission request it makes is refused.

## License

Code and card data (`data/`) are licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Illustrations, 3D models, music, flavor text, the world setting
and the game name are not covered by these licenses; all rights reserved.
