# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `anoomark-uii` (MIT OR Apache-2.0): MIL-STD-130 Unique Item Identifiers for military item marking. Build construct 1 and construct 2 UIIs from a CAGE code, DUNS number or DoDAAC (checked for the A-Z, 0-9, `-`, `/` character set and the 50-character limit), write the ISO/IEC 15434 message for the Data Matrix mark with Data Identifiers (format 06), ATA text elements (format 12) or a GS1 GIAI (format 05), and read a scanned mark back to its UII (the older DD format included). Marks with two enterprise identifiers, or a qualifier that appears twice with different values, are refused rather than guessed. `to_zpl` gives a `^BX` field that the previewer renders and reads back to the same UII. CLI: `anoomark uii`. New `uii_parse` fuzz target.
- Straight lines: a `line` element takes `direction` `horizontal` or `vertical` as well as `down`/`up`, and needs none when it is no taller (or no wider) than its thickness. A diagonal without a direction is refused with a message that says what to write. AI models drawing label rules kept writing `"direction": "horizontal"` or leaving it out, and the template failed to load.
- Date fields: a template field with `"date": "yymmdd"` (or `yyyymmdd`, `iso`) prints a date in that form whatever form the ERP sends: `2027-04-24`, `20270424`, `270424`, or with `"date_order": "mdy"`/`"dmy"`, `4/24/2027` and `24.04.2027`. Dynamics 365 sends batch expiry dates in the user's format (`4/24/2020` for US English), while GS1 application identifier (17) needs `YYMMDD`; found printing a GS1 carton label from a D365 batch. See [docs/templates.md](docs/templates.md#fields).
- MCP server: `preview_label` returns a PNG image of the label, text included, so an AI assistant can see what it built and compare it with a photo of the original (`include_svg` now defaults to false). New prompt `label_engineer`: the AI label engineer playbook (photo, PDF or ZPL in; checked template out; a person approves). `anoomark preview -o label.png` writes a PNG. The CLI binary grows by about 3 MB (SVG renderer); the agent is unchanged.
- Label check on approval: the agent runs the preflight check on a draft before approving it, and refuses with 409 and the report when it finds errors, unless the approver sets `override_check` and writes a note saying why. The review page shows the report under each version and holds the Approve button until then; `POST /v1/preview` returns it as `check`. Every approval's audit record says what the check found. See [docs/template-approvals.md](docs/template-approvals.md#the-label-check).
- `anoomark mcp`: a Model Context Protocol server on stdio, so AI assistants and agents can import, compile, preview and preflight-check labels (`import_zpl`, `compile_template`, `preview_label`, `check_label`, `gs1`). Read-only: no printing, files or network. Speaks the stateless 2026-07-28 protocol revision and the earlier `initialize`-based revisions (2024-11-05 to 2025-11-25). See [docs/mcp.md](docs/mcp.md).
- Preflight check before printing: `anoomark check` (ZPL, or a template with data) and the new `anoomark-check` crate (MIT OR Apache-2.0). Every barcode is read back from the printed dots with an independent decoder (rxing) and compared with its data; quiet zones are checked for marks, text and the label edge; anything cut off at the edge, bars under 0.19 mm, invalid GS1 data and broken GS1 pairing across the label are reported. Findings have a severity, a stable code and a plain-language message; `--json` gives the report as JSON and the command exits 1 on errors. All 10 real-world labels, the 10 example labels and 18 of 19 carrier labels pass; the 19th really has a graphic printed across a barcode. See [docs/check.md](docs/check.md).
- `anoomark-zpl`: `Label::symbols` lists every barcode drawn (symbology, box, X dimension, rotation, expected data, GS1, field shapes); `Shape::bounds` gives a shape's box, rotated text included.

### Fixed
- Import: text keeps the built-in printer font it was printed with (bitmap fonts `A` to `H`, `P` to `V`) instead of being mapped to the scalable font 0, and rotated text placed with `^FT` keeps its baseline anchor, so it no longer moves after import. Found by migrating a library of 46 public print jobs; the carrier label test now checks that every text lands in the same place (within a dot), not only that the same words appear. New template keys `font` and `baseline` on text; `anoomark_zpl::font_params` gives the `^A` height and width that draw a character cell.
- Preview: text in scalable font 0 now gives each character its own advance (narrow `I`, `t`, `:` and spaces, wide `M`, `W`), from the public metrics of Liberation Sans Bold, instead of one average width for all. Captions such as `Item:` on the Dynamics 365 license plate label no longer run into the value placed after them; trailing spaces no longer stretch the drawn text. Bitmap fonts A–H stay fixed-pitch. The label D365 sent during the live mobile receiving test is now a regression test ([fixture](crates/anoomark-zpl/tests/fixtures/d365/README.md)).

## [0.2.0] - 2026-12-18

Pre-alpha. The first release tested against a live Dynamics 365 environment: a free D365 Supply Chain Management trial printed through the AnooMark agent from the browser (ZPL and variables layouts) and from the Warehouse Management mobile app during purchase-order receiving, to the AnooMark printer emulator ([results](docs/poc/results.md)). Not yet tested on a physical printer. Also new: label template versions with four-eyes approval, a tamper-evident audit log, a label review page, webhook alerts, a fleet view, a failover pair, install and upgrade scripts, and preview and import of real-world ZPL including 19 carrier labels.

### Upgrading from 0.1.0
- An agent with no `users` and no shared secret now refuses requests that are not addressed to localhost, and write requests that are not JSON. Set a secret or users before exposing the agent on a network.
- Failover is new in this release; a standby waits for an administrator unless `takeover = "automatic"`.

### Added
- 19 real carrier labels (UPS, UPS SurePost, FedEx, USPS, DHL Paket, DHL Parcel UK, DPD, GLS, Amazon Shipping, Swiss Post, Posten, Pocztex and others) from the MIT-licensed [zebrash](https://github.com/ingridhq/zebrash) test set, as carrier systems send them to printers ([sources](crates/anoomark-zpl/tests/fixtures/carriers/README.md)). In CI every barcode on them is read back with rxing, and each label is imported, compiled back and compared dot for dot: all 19 are identical.
- Preview: Aztec Code (`^BO`, new encoder `anoomark_zpl::aztec`, Apache-2.0 only, see NOTICE), graphic symbols (`^GS`), right-justified fields (`^FO`/`^FT` third parameter), `^FT` without a position (continues after the last text), Data Matrix with a fixed size (`^BX` columns and rows). Labels without `^LL` are as long as what they draw.
- Templates: symbology `aztec` with `aztec_size`; `columns`/`rows` for Data Matrix; `error_correction` for QR; `font_width_mm` on text; `reverse` on boxes and barcodes; `white` on lines. A group separator in Code 128 content prints as FNC1.
- Import: all of the above, `^LRY` reverse labels, condensed fonts and QR levels. Carrier codes with FNC1 that are not GS1 data, and labels whose GS1 barcodes do not form one GS1 message, are kept as Code 128 with FNC1 (one warning). Barcode data the symbology cannot encode, which printers leave blank, is left out with a warning.
- Preview of real-world ZPL from other systems ([examples/real-world](examples/real-world)): ten labels (Dynamics 365 license plate, wave carton and container labels, GS1 logistic pallet, ITF-14 case, GS1 Data Matrix pharma, parcel label with MaxiCode and PDF417, AIAG B-10, GHS drum, stored format recall) preview with no warnings, and every barcode on them is read back with an independent decoder (rxing) in CI.
- Preview: Code 39 (`^B3`), Interleaved 2 of 5 / ITF-14 (`^B2`), PDF417 (`^B7`, text/numeric/byte compaction, security 0–8, truncated) and MaxiCode modes 2, 3, 4 and 6 (`^BD`). New encoders `anoomark_zpl::linear`, `anoomark_zpl::pdf417` and `anoomark_zpl::maxicode`; the last two carry ZXing tables and are Apache-2.0 only (see NOTICE), so the crate license is now `(MIT OR Apache-2.0) AND Apache-2.0`. No new runtime dependencies.
- Preview: circles and ellipses (`^GC`, `^GE`), diagonal lines (`^GD`), rounded and white boxes (`^GB…,W,r`), field reverse (`^FR`) and reverse label (`^LRY`), bitmap fonts A–H and P–V at their ZPL sizes and magnifications, downloaded fonts (`^A@`), stored graphics (`~DG` + `^XG`/`^IM`), stored formats (`^DF` + `^XF` with `^FN` values) and `^SN` serial fields.
- Preview: files with several formats show the first one that draws something, so the setup-only format that label software and Dynamics 365 put first no longer gives an empty preview; page settings from earlier formats carry over.
- `Label::rasterize` turns a preview into a 1-bit image at printer resolution (text excluded), for pixel checks and barcode verification. `Shape` gains `Ellipse`, `Polygon` and `Paint` (white and reversed shapes); the SVG draws reversed fields with difference blending, which is exact on a white label.
- Templates: symbologies `code39`, `itf` (ITF-14), `pdf417` and `maxicode` with options `check_digit`, `ratio`, `columns`, `security_level`, `row_height` and `mode`; new elements `ellipse` (circles) and `line` (diagonals); `rounding` and `white` on boxes; `reverse` on text. See [docs/templates.md](docs/templates.md).
- `anoomark import` reads all ten [real-world labels](examples/real-world): the new barcodes and shapes, printer fonts A–H and P–V (mapped to the scalable font at the same height, one warning), downloaded graphics (`~DG` with `^XG`/`^IM`), multi-format files (settings carry over, the label that draws is imported) and `^DF`/`^XF` files (recalled values become field defaults). In CI each one is imported, compiled back and compared with the original pixel by pixel: all ten are identical.
- Templates: `wrap` on text (ZPL `^FB` field blocks) for addresses and descriptions; `anoomark import` keeps `^FB` blocks and the previewer wraps them.
- Agent: `POST /v1/failover/takeover` (role `admin`) for a standby to take over from a stopped primary.

### Changed
- Failover: a standby no longer takes over by itself unless `takeover = "automatic"`. By default it reports a silent primary and waits for an administrator, so a network split cannot print the same labels twice. **Existing standbys that relied on automatic takeover must add `takeover = "automatic"`.**

### Fixed
- Data Matrix: data starting with a macro 05/06 header (`[)>` RS `06` GS) but without the closing RS EOT lost its last two bytes, and short data of that kind crashed the preview and import (found by fuzzing). The macro shortcut is now used only for complete macros.
- PDF417: a byte shift inside text compaction no longer resets the text sub-mode, which garbled FedEx labels.
- Preview: rotated `^FT` fields turn about their anchor; a `^XA` inside an open format is ignored; a format holding only comments (`^FX`) no longer counts as the label; fractional positions and box sizes snap to whole printer dots; font 0 character widths follow the printer's proportions more closely.
- Templates: control characters in field data (tab, carriage return and others) are hex-escaped like `^`, `~` and `_`, so the printer no longer acts on them.
- Agent: atomic file writes use a unique temporary file each time; two overlapping writers of the same file could make one fail with "not found".
- Code 128: a `>` in barcode data is sent as `><`. It was read by the printer as the start of a control code, so the barcode encoded different data.
- Windows installer: upgrading an agent that listens on `0.0.0.0` or `[::]` no longer rolls back; the health check uses the loopback address.
- Failover hardening after the Stage 3 review: heartbeats no longer wait behind job copies, a standby that has never heard its primary does not take over, the primary checks its token at start-up, a restarted primary does not reprint jobs its standby printed, a restarted standby remembers a takeover, a passive primary takes jobs back if its standby disappears, copies are audited on the standby (`job_replicated`) and refused for unknown printers or while active, and copy retries are bounded. Alerts: one `job_failed` per printer per minute and at most 4 webhook calls at once. Install scripts: secrets and config created private (SIDs on Windows, umask on Linux), `--prefix` must be AnooMark's own folder and only version folders are removed.
- Install and upgrade scripts: `scripts/install/install.sh` (Linux and Raspberry Pi, hardened systemd unit) and `scripts/install/install.ps1` (Windows service). Checksums verified, config and secret created on first install, automatic rollback when an upgrade does not come back healthy, offline mode. Tested on fresh runners in CI. See [docs/install.md](docs/install.md).
- Agent: failover pair (`[failover]`, role `primary` or `standby`). The primary copies every accepted job to the standby and sends heartbeats; the standby takes over after `takeover_after_secs` of silence and prints the copies; `/healthz` answers 503 on the passive agent for load-balancer health checks; `POST /v1/failover/release` hands printing back. New role `replicate`, audit events `job_taken_over` and `job_handed_over`. See [docs/failover.md](docs/failover.md).
- Agent: fleet view. `[[fleet]]` lists other agents; `/fleet` shows every site and its printers on one page, with problems first; `GET /v1/site` and `GET /v1/fleet`. See [docs/fleet.md](docs/fleet.md).
- Agent: webhook alerts (`[[alerts]]`, `site`, `alert_grace_secs`) for printers in error or offline, recovery, failed jobs and a broken audit log, in JSON or as `{"text": ...}` for Slack and Teams. See [docs/alerts.md](docs/alerts.md).
- Agent hardening after the Stage 2 review: the audit record is written before a job is spooled, jobs resumed from the spool are audited, a failed audit write is rolled back (or stops the agent from accepting jobs), records cut from the end of the log while the agent was stopped are caught at start-up, spool and template files are flushed to disk, and without users or a secret the API refuses requests not addressed to localhost and non-JSON writes. Templates are limited to 1000 mm per side and 2000 elements.
- Agent: label review page at `/preview` for quality and production staff: pick a template, see the draft next to the approved version with editable sample data at 203/300/600 dpi, and approve, reject or withdraw it. No outside scripts, strict Content-Security-Policy, token kept for the tab only. `POST /v1/preview` renders any stored version to SVG with its ZPL and warnings.
- Agent: template versions with four-eyes approval. `POST /v1/templates/{name}/versions` stores a new draft version; someone other than its author approves or rejects it; jobs print only the approved version, and the previous one becomes `superseded`. Stored in `template_store` with SHA-256 checks; every step is in the audit log. See [docs/template-approvals.md](docs/template-approvals.md).
- Agent: named API users with roles (`print`, `edit`, `approve`, `audit`, `admin`) in `[[users]]`, holding only token hashes; `anoomark-agent new-token`; `GET /v1/me`. The audit log records who asked for each job. The shared secret still works as user `api` with every role.
- Agent: tamper-evident audit log (`audit_file`, `audit.jsonl` by default). Every accepted, printed and failed job is one hash-chained JSON line with the time, printer, template, copies and SHA-256 of the exact label bytes. A job whose audit record cannot be written is refused. `GET /v1/audit` pages through it and `GET /v1/audit/verify` checks the chain, including records cut from the end. See [docs/audit.md](docs/audit.md).
- [Real-world label set](examples/labels): ten formats (GS1 pallet SSCC and carton, medical device UDI, pharmaceutical unit, battery passport QR, chemical label with pictogram, warehouse location, retail shelf, asset tag, shipping), compiled at 203/300/600 dpi and previewed without warnings in CI. `scripts/labels.sh` regenerates them.
- EAN-13, UPC-A and EAN-8: template symbologies `ean13`, `upc_a`, `ean8` (check digits verified) and preview of `^BE`, `^BU`, `^B8`. Encoder in `anoomark_zpl::ean`.
- GS1 pairing rules (e.g. (37) needs (00) with (02)) are checked across all GS1 barcodes on a label, as on a GS1 logistic label. `anoomark-gs1`: `Message::parse_unpaired` and `Message::combine`.
- Agent: printer status over ZPL `~HS`. Before each job and every `status_interval_secs` while idle, the agent asks the printer for its status; while it reports paper out, head open, ribbon out, paused or similar, jobs wait in the agent's spool instead of the printer's memory, and these holds do not count toward `max_attempts`. `/v1/printers` and the status page show `error` with the problems. Printers that do not answer are printed to as before; `status_check = false` turns it off. The emulator answers `~HS` and can fake a fault (`anoomark emulate --fault paper-out`). Parser in `anoomark_zpl::status`.
- Agent: HTTPS with `[tls] cert`/`key` (rustls, ring provider) and `auth_secret_file`.
- Agent: runs as a Windows service (`anoomark-agent service install|uninstall`), automatic delayed start, restarts on failure, logs next to its config. See [docs/windows-service.md](docs/windows-service.md).
- `anoomark import`: turn ZPL that an existing system prints (BarTender, NiceLabel, Loftware, D365 or hand-written), or a `^DF` stored format with `^FN` fields, into a template. Logos become PNG images, GS1 barcodes become `gs1_128`/`gs1_data_matrix`, and anything not imported is reported. See [docs/import.md](docs/import.md). New `zpl_import` fuzz target.
- Templates: `gs1_128` and `gs1_data_matrix` symbologies (bracketed GS1 element strings, checked with `anoomark-gs1` at compile time), `rotation` on text and barcodes, and an `image` element for logos (PNG, scaled and thresholded to a `^GF` graphic with ZPL compression). New [docs/templates.md](docs/templates.md).
- Preview: Code 128 mode D (GS1-128 with bracketed data) and ZPL invocation codes (`>8` FNC1, subset codes, `><`).
- `anoomark-zpl`: `code128::Input` with FNC1, `encode_input`, `from_gs1_parens`, `from_zpl_invocations`; `gf::encode_ascii_compressed` and `gf::gf_command`.
- Preview: Data Matrix ECC 200 (`^BX`, including GS1 Data Matrix with FNC1 escapes), logos and other inline graphics (`^GF` ASCII hex with ZPL compression, `:B64:` and `:Z64:`), and rotated text and barcodes (`R`, `I`, `B` orientations and `^FW`). Data Matrix uses the `datamatrix` crate (MIT OR Apache-2.0). `Shape::Text` gains a `rotation` field.
- Agent: USB and shared printers. A printer `address` of `device:/dev/usb/lp0` (Linux) or `device:\\localhost\ShareName` (Windows) writes raw ZPL to the device instead of TCP port 9100.
- `anoomark-gs1` (MIT OR Apache-2.0): GS1 Application Identifiers from GS1's Syntax Dictionary, element strings, barcode data and GS1 Digital Link URIs, with conformance tests against the GS1 Digital Link standard's examples. CLI: `anoomark gs1`.
- Edge benchmark ([docs/benchmarks/edge-benchmark.md](docs/benchmarks/edge-benchmark.md), `scripts/edge-bench.sh`): cold start, throughput, CPU per label and memory of the release binaries on Arm, compared with published Windows label-server requirements.
- Security and governance: coverage-guided fuzzing of the parsers ([fuzz/](fuzz/)), OpenSSF Scorecard, a CycloneDX SBOM per binary in each release, [GOVERNANCE.md](GOVERNANCE.md) and [MAINTAINERS.md](MAINTAINERS.md).
- Agent: a status page at `/` (version, printer names and state, queue depth; never addresses, errors or job data).
- Live proof-of-concept kit: [docs/poc/live-poc.md](docs/poc/live-poc.md) (D365 SCM trial to a real Zebra printer through a Cloudflare Tunnel, test plan and demo runbook), `scripts/poc/start-poc.ps1`, `scripts/poc/smoke-test.sh` and `scripts/poc/printer-setup.zpl`.

### Fixed (Stage 1 review)
- Agent: a Zebra printer sends no `~HS` reply while out of paper, out of ribbon or with the head open. A printer that has answered before and goes silent is now held (`error`, "no status reply") instead of printed to. Printers that never answer are detected after three checks and no longer cost 2 s per job; an unexpected reply no longer marks a printer offline or uses up attempts.
- Emulator: `--fault paper-out|head-open|ribbon-out` now stays silent to `~HS`, like a real printer.
- Compiler: plain `data_matrix` names a `^BX` escape character that does not occur in the data, so `~` or similar in the data can no longer be read as an escape sequence.
- Import: GS1 barcodes whose data is not valid GS1 are imported as plain barcodes with a warning instead of silently losing their separators; `^BX` escape sequences in plain Data Matrix are resolved.
- Preview: at most 500,000 shapes and 2 MiB per `^GF` graphic (placeholder beyond), so hostile ZPL cannot exhaust memory; `:Z64:` data longer than declared is truncated like the other encodings; non-finite numbers (`inf`, `NaN`) are ignored.
- Agent: warns at start when serving plain HTTP on a non-loopback address.

### Changed
- `anoomark-zpl` is now licensed `MIT OR Apache-2.0` so any project can use it, and gets its own README and a robustness test (random and truncated ZPL never panics). The rest of AnooMark stays AGPL-3.0-only with a commercial option.
- Added a `funding.json` manifest.

### Fixed
- CLI: HTTPS URLs work (`anoomark d365 simulate --url https://...` failed with "TLS required"). Uses rustls with the ring provider and Mozilla's root certificates.

## [0.1.0] - 2026-12-15

First tagged release. Pre-alpha: APIs and the template format will change before 1.0. Tested against simulated Dynamics 365 requests and the AnooMark printer emulator only, not yet against a live D365 environment or physical printers.

### Added
- Release binaries: static Linux builds for x86_64, aarch64 and armv7 (Raspberry Pi class boards), macOS (Apple silicon and Intel) and Windows x86_64, with SHA-256 checksums and build provenance attestations.
- CI runs the test suite, the D365 end-to-end demo and an agent footprint measurement on native arm64 runners, and the armv7 build end to end under qemu.
- `scripts/edge-footprint.sh` and [docs/edge-footprint.md](docs/edge-footprint.md): binary size and memory of the edge agent.
- `examples/d365/demo.sh` accepts `ANOOMARK_BIN` to run against prebuilt binaries.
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

[Unreleased]: https://github.com/anoo-ai/anoomark/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/anoo-ai/anoomark/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/anoo-ai/anoomark/releases/tag/v0.1.0
