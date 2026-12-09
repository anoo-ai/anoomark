# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `anoomark-core`: declarative label templates in millimetres, field binding and validation, ZPL II compiler with `^FH` escaping of field data.
- `anoomark-zpl`: ZPL tokenizer with `^CC`/`^CT` support, SVG preview renderer (text, boxes, Code 128, QR), linter, Code 128 encoder with automatic B/C subsets.
- `anoomark` CLI: `compile`, `preview`, `lint`, `send`.
- WebAssembly build of the core crates in CI.
