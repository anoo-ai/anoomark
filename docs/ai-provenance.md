# AI-assisted code record

Some funders and downstream users want to know which code was drafted by an AI model. This file records it. Every AI-drafted file is reviewed, tested and owned by the maintainers before it is merged, and it follows the same clean-room rules as human-written code ([clean-room.md](clean-room.md)): models are asked to work only from public standards and specifications, and their output is checked against independent test vectors the maintainers write.

Most of AnooMark is written by the maintainers with Anthropic's Claude as a coding assistant; those commits carry a `Co-authored-by: Claude` trailer. The table below lists code first drafted by **another** model (Google Gemini through the Antigravity CLI), so it can be identified, reviewed again or rewritten if a funder requires it.

| Code | Drafted by | Pull request | What the maintainers changed or added |
|---|---|---|---|
| `crates/anoomark-zpl/src/gf.rs` (all but the `maintainer_tests` module) | Gemini 4 Neon (medium), Dec 2026 | Preview: Data Matrix, logos, rotation | License header, integration into the renderer, independent test vectors (`maintainer_tests`) including a zlib bomb check |

Commits that include Gemini-drafted code carry an `Assisted-by: Google Gemini (Antigravity CLI)` trailer.
