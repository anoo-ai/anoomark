# AI-assisted code record

Some funders and downstream users want to know which code was drafted by an AI model. This file records it. Every AI-drafted file is reviewed, tested and owned by the maintainers before it is merged, and it follows the same clean-room rules as human-written code ([clean-room.md](clean-room.md)): models are asked to work only from public standards and specifications, and their output is checked against independent test vectors the maintainers write.

Most of AnooMark is written by the maintainers with Anthropic's Claude as a coding assistant; those commits carry a `Co-authored-by: Claude` trailer. The table below lists code first drafted by **another** model (Google Gemini through the Antigravity CLI), so it can be identified, reviewed again or rewritten if a funder requires it.

| Code | Drafted by | Pull request | What the maintainers changed or added |
|---|---|---|---|
| `crates/anoomark-zpl/src/gf.rs`: the decoder (`decode_graphic_field` and its `tests` module) | Gemini 4 Neon (medium), Dec 2026 | #24 Preview: Data Matrix, logos, rotation | License header, integration into the renderer, independent test vectors (`maintainer_tests`) including a zlib bomb check |
| `crates/anoomark-zpl/src/gf.rs`: the encoder (`encode_ascii_compressed`, `gf_command`, `encoder_tests`) | Gemini 3.8 Flash (medium), Dec 2026 | GS1-128, GS1 Data Matrix, rotation and logos in templates | Removed a duplicate stub function the draft left in; independent round-trip vectors in `maintainer_tests` |
| `crates/anoomark-zpl/src/code128.rs`: `Input`, `encode_input`, `widths`, `from_zpl_invocations`, `from_gs1_parens` and their tests (the original encoder and pattern table are maintainer-written) | Gemini 3.8 Flash (medium), Dec 2026 | GS1-128, GS1 Data Matrix, rotation and logos in templates | Independent decoder-based round-trip tests (`maintainer_tests`); integration into the previewer |
| `crates/anoomark-zpl/src/ean.rs` (EAN-13, UPC-A, EAN-8 encoder and its `tests`) | Gemini 3.8 Flash (medium), Dec 2026 | Real-world label set, EAN/UPC | Fixed two clippy warnings; independent decoder-based tests (`maintainer_tests`); preview and compiler integration |
| `crates/anoomark-zpl/src/status.rs` (`~HS` host status parser and its `tests`) | Gemini 3.8 Flash (medium), Dec 2026 | Agent: printer status, HTTPS, Windows service | Moved from the agent into the MIT crate; independent tests (`maintainer_tests`); integration into the agent queue |
| `crates/anoomark-agent/src/service.rs` and the `serve`/subcommand split in `src/main.rs` | Gemini 3.8 Flash (medium), Dec 2026 | Agent: printer status, HTTPS, Windows service | Fixed calls that did not compile against windows-service 0.8, added failure actions and delayed start, status helper; TLS and secret file in `serve` are maintainer-written |

Commits that include Gemini-drafted code carry an `Assisted-by: Google Gemini (Antigravity CLI)` trailer.
