# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `anoomark-agent`: edge agent with HTTP API (`/v1/jobs`, `/v1/printers`, `/v1/jobs/{id}`), bearer-token auth, durable on-disk spool, per-printer in-order delivery with exponential backoff, resume after restart.
- `anoomark-d365`: Dynamics 365 SCM external label service connector (ZPL and variable layouts) and a D365 request simulator.
- `anoomark emulate`: raw-TCP printer emulator that saves labels as ZPL + SVG.
- `anoomark d365 simulate` and end-to-end demo scripts (`examples/d365`).

### Changed
- Minimum supported Rust version is now 1.89.
- `anoomark-core`: declarative label templates in millimetres, field binding and validation, ZPL II compiler with `^FH` escaping of field data.
- `anoomark-zpl`: ZPL tokenizer with `^CC`/`^CT` support, SVG preview renderer (text, boxes, Code 128, QR), linter, Code 128 encoder with automatic B/C subsets.
- `anoomark` CLI: `compile`, `preview`, `lint`, `send`.
- WebAssembly build of the core crates in CI.
