# Contributing to AnooMark

Thanks for helping make labeling infrastructure open. This guide covers how to report problems, propose changes, and get a pull request merged.

> **We are not accepting outside pull requests yet.** Our Contributor License Agreement is still being finalized, and we will not merge code from outside contributors until it is. Until then, the best ways to help are issues, printer compatibility reports and feedback. Pull requests opened in the meantime may be closed without review; please open an issue instead.

## Ways to help

- **Printer compatibility reports.** Tell us which printer, firmware and language you tested, what worked and what did not. Use the *Printer compatibility* issue form. These are as valuable as code.
- **Bug reports and feature requests** through the issue forms.
- **Pull requests** for bugs, docs, tests, and roadmap items. For anything larger than a small fix, open an issue first so we can agree on the approach.

## Ground rules

1. **Clean room only.** Work only from public specifications, public documentation and your own testing against real or emulated printers. Never decompile, disassemble or inspect proprietary label software, and never paste vendor code or copyrighted documentation text into the repository. Read [docs/clean-room.md](docs/clean-room.md) before your first contribution.
2. **Sign the CLA.** All contributors sign our [Contributor License Agreement](CLA.md) once, by commenting on their first pull request. Why a CLA and not a DCO is explained in [docs/decisions/0001-cla-over-dco.md](docs/decisions/0001-cla-over-dco.md).
3. **Be kind.** Follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Development setup

You need a stable Rust toolchain (the repository pins `stable` with `rust-toolchain.toml`).

```bash
git clone https://github.com/anoo-ai/anoomark
cd anoomark
cargo test --workspace
```

Before you push, run what CI runs:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --target wasm32-unknown-unknown -p anoomark-core -p anoomark-zpl -p anoomark-d365
bash examples/d365/demo.sh
```

`cargo deny check` (licenses and advisories) also runs in CI. Install it with `cargo install cargo-deny` to run it locally.

## Pull requests

- Keep each pull request focused on one change, and include tests. Rendering changes should include a test that checks the produced shapes or ZPL.
- If you change compiler output, update the golden example (see `crates/anoomark-core/tests/golden.rs`) and explain the change.
- Every new source file starts with the SPDX header:
  ```rust
  // SPDX-License-Identifier: AGPL-3.0-only
  // Copyright (c) 2026 ANOO Intelligence, LLC
  ```
  As stated in the CLA, you keep the copyright to your contribution. The header names the project's licensor.
- New dependencies must use a license on the allow list in `deny.toml` (permissive licenses compatible with AGPL-3.0).
- Use clear commit messages. We squash-merge, so the pull request title becomes the commit title.

## Decision records

Significant technical and governance decisions are recorded in [docs/decisions](docs/decisions). Propose a new one with a pull request.

## Questions

Open a [discussion or issue](https://github.com/anoo-ai/anoomark/issues), or email geeta@anoo.ai.
