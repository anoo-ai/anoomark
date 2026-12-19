# Fuzzing

Coverage-guided fuzz targets (cargo-fuzz / libFuzzer) for the code that reads untrusted input:

| Target | What it checks |
|---|---|
| `zpl_render` | ZPL parser, renderer and SVG output never panic |
| `code128` | Code 128 encoder rejects what it cannot encode, never panics |
| `uii_parse` | Scanned MIL-STD-130 marks never panic, and every UII read back is re-marked and read again to the same UII |
| `gs1_parse` | GS1 element strings and Digital Link URIs never panic, and whatever parses round-trips |
| `template_compile` | Label templates and print data from the agent API compile or fail cleanly |

Run one locally (needs a nightly toolchain):

```sh
cargo install cargo-fuzz
cd fuzz
mkdir -p corpus/gs1_parse && cp seeds/gs1_parse/* corpus/gs1_parse/
cargo +nightly fuzz run gs1_parse corpus/gs1_parse -- -max_total_time=300
```

CI runs every target for a few minutes on each pull request that touches the parsers, and longer every week (`.github/workflows/fuzz.yml`). Inputs that once crashed are kept in `seeds/` as regression cases.

Found so far: two bugs in `anoomark-gs1` before its first release (a value containing `(01)` did not survive the bracketed round trip, and non-ASCII bytes in barcode data caused a panic). Both fixed, with tests.
