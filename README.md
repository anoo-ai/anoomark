# AnooMark™

**An open-source label control plane for mixed printer fleets.**
Design a label once, keep it in Git, and print it the same way on any printer, from any ERP, at the edge.

[![CI](https://github.com/anoo-ai/anoomark/actions/workflows/ci.yml/badge.svg)](https://github.com/anoo-ai/anoomark/actions/workflows/ci.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/anoo-ai/anoomark/badge)](https://scorecard.dev/viewer/?uri=github.com/anoo-ai/anoomark)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)
[![Commercial license available](https://img.shields.io/badge/commercial%20license-available-green.svg)](COMMERCIAL.md)

> **Status: pre-alpha (v0.2.0).** The core compiler, previewer, edge agent and Dynamics 365 connector run today, and a live Dynamics 365 trial has printed through AnooMark (browser, variables and mobile receiving labels) to an emulated printer; see [docs/poc/results.md](docs/poc/results.md). APIs and the template format will change before 1.0.
>
> **Not accepting outside pull requests yet.** Issues, printer compatibility reports and feedback are very welcome. We will open up code contributions once our contributor agreement has been finalized.

> **This demo uses an emulated printer and simulated requests.** No physical printer has been tested yet; see [printer test results](docs/printer-testing.md). A real printer can behave differently.

![Demo: simulated Dynamics 365 label requests printed by the AnooMark edge agent on an emulated printer, including a printer outage; the waiting labels print afterwards](docs/img/demo.gif)

*A real recorded run: D365 requests are simulated and the printer is emulated. The agent spools each job to disk and retries in order, so the label sent while the printer was offline still prints. Website and early access: [anoo.ai](https://anoo.ai).*

![A serialized product label rendered by AnooMark's previewer](docs/img/product-serial-4x2.png)

*Rendered by `anoomark preview` from a template, no printer required. Code 128 serial plus a GS1 Digital Link QR code.*

## Why

Warehouses and factories print millions of labels a day, yet labeling is still one of the least modern layers of the supply chain stack:

- **Mixed fleets are the norm.** Sites run printers from several vendors, each with its own command language, and templates get copied and hand-edited per model and per resolution.
- **Labels are business-critical but invisible to engineering.** Templates live on shared drives and desktop tools, not in version control, with no review, no tests and no rollback.
- **Compliance is shifting under everyone's feet.** The move from linear barcodes to 2D (GS1 Digital Link, the 2027 retail "Sunrise" for 2D at point of sale) and digital product passports means every template needs to change, across every site.
- **Printing has to keep working when the network does not.** A label that cannot print stops a dock door.

AnooMark treats labels like code: declarative templates, deterministic compilation, previews in CI, and a lightweight edge agent that sits next to the printers.

## Before you rely on it

AnooMark is pre-alpha software and comes with **no warranty**, to the extent the law allows ([LICENSE](LICENSE), sections 15 to 17). You do not have to accept anything to download or run it. Please do these four things first, because a wrong or missing label can stop a shipment or worse:

1. **Print on your own printers** and scan the result. A preview is not a print.
2. **Keep your current way of printing** until AnooMark has run beside it for a while.
3. **Copy backups to another machine.** The agent makes one before each new version runs: [backup and restore](docs/backup-restore.md).
4. **Do not use it yet** as the only control on labels where an error can hurt someone (medicines, medical devices, chemicals).

More: [using AnooMark safely](docs/safe-use.md). Something went wrong? [SUPPORT.md](SUPPORT.md).

## Install

To run the edge agent as a service with checksum checks and safe upgrades, use the install script for [Linux and Raspberry Pi or Windows](docs/install.md). Or:

Download a release archive from [GitHub Releases](https://github.com/anoo-ai/anoomark/releases). Each one holds two programs, `anoomark` (CLI, emulator, simulators) and `anoomark-agent` (edge agent), plus an example config.

- **Linux:** static binaries for x86_64, aarch64 (64-bit ARM, e.g. Raspberry Pi with a 64-bit OS) and armv7 (32-bit ARM, e.g. Raspberry Pi OS 32-bit). No dependencies.
- **macOS** (Apple silicon and Intel) and **Windows** (x86_64).

Each release lists SHA-256 checksums and a build provenance attestation (`gh attestation verify <file> --repo anoo-ai/anoomark`). The agent is about 3 MB on disk and uses a few MiB of memory; see [docs/edge-footprint.md](docs/edge-footprint.md), and the [edge benchmark](docs/benchmarks/edge-benchmark.md) for cold start, throughput and a comparison with Windows label servers. Or build from source with `cargo build --release` (Rust 1.89+).

## What works today

```bash
# Build
cargo build --release

# Compile a template + data to ZPL for a 203 dpi printer (300 and 600 work too)
anoomark compile examples/templates/product-serial-4x2.json \
  -d examples/templates/product-serial-4x2.data.json -o label.zpl

# Preview any ZPL as a true-to-scale SVG, no printer needed
anoomark preview label.zpl -o label.svg

# Preflight check: read back every barcode, check quiet zones, edges,
# bar widths and GS1 data; exit status 1 on errors (--json for programs)
anoomark check label.zpl

# Let an AI assistant import, compile, preview and check labels (MCP server,
# read-only): claude mcp add anoomark -- anoomark mcp
anoomark mcp

# Lint ZPL: list commands the previewer does not support or approximates
anoomark lint label.zpl

# Import a label your current system prints (see docs/import.md)
anoomark import existing-label.zpl --dpi 203 -o template.json

# Send to a network printer's raw port
anoomark send label.zpl --printer 192.168.1.50:9100

# No printer? Run the emulator: it saves every label it receives as ZPL + SVG
anoomark emulate --listen 127.0.0.1:9100 --out printed
```

### Edge agent and Dynamics 365

The edge agent runs next to the printers. It accepts jobs over HTTP, writes each one to disk before acknowledging it, and prints in order with retries, so labels survive printer outages and restarts. Delivery is at least once: if the agent stops in the instant between the printer accepting a label and the agent recording it, that label prints again on restart, and the audit log says so. [What a job survives](docs/outages.md).

```bash
ANOOMARK_SECRET=change-me anoomark-agent --config examples/agent.toml
```

It also serves the **Dynamics 365 Supply Chain Management external label service** endpoint. D365 can send merged ZPL, or just field values that AnooMark renders with a version-controlled template. Try the whole flow with no ERP and no printer:

```bash
bash examples/d365/demo.sh                                            # Linux / macOS
powershell -ExecutionPolicy Bypass -File examples\d365\demo.ps1      # Windows
```

Setup guide: [docs/connectors/d365.md](docs/connectors/d365.md).

| Capability | Status |
|---|---|
| Declarative JSON templates in millimetres, resolution-independent ([format](docs/templates.md)) | ✅ |
| Templates: Code 128, GS1-128 and GS1 Data Matrix with check-digit and pairing validation, EAN-13, UPC-A, EAN-8, QR, Data Matrix, logos (PNG), rotation | ✅ |
| [Real-world label set](examples/labels): 10 formats (GS1 pallet and carton, UDI, pharma, battery passport, chemical, retail, shipping, asset, location), tested at 203/300/600 dpi | ✅ |
| Field binding with required/default/length/numeric validation | ✅ |
| Compile to ZPL II with safe escaping of field data (`^FH`) | ✅ |
| ZPL parser (incl. `^CC`/`^CT` prefix changes) | ✅ |
| Import existing ZPL labels (printed or `^DF`/`^FN` stored formats) as templates ([how](docs/import.md)) | ✅ |
| SVG preview: text, boxes, lines, Code 128, QR, Data Matrix (incl. GS1), logos (`^GF`), rotated fields | ✅ |
| Code 128 encoder with automatic subset B/C switching | ✅ |
| Text blocks and stored graphics (`^XG`) in preview | 🔜 |
| Core crates build for `wasm32-unknown-unknown` (browser designer, ERP extensions) | ✅ |
| Edge agent: HTTP API, durable spool, in-order delivery with retry, printer status | ✅ |
| Printer emulator for tests and demos | ✅ |
| Dynamics 365 SCM external label service connector (ZPL and variable layouts) | 🧪 preview |
| Agent: HTTPS, printer status over `~HS` (jobs wait in the spool while a printer reports paper out or head open), Windows service ([setup](docs/windows-service.md)) | ✅ |
| Agent: tamper-evident audit log of every accepted, printed and failed label (hash-chained JSON Lines, [details](docs/audit.md)) | ✅ |
| Agent: template versions with four-eyes approval, named users with roles (print, edit, approve, audit) ([how](docs/template-approvals.md)) | ✅ |
| Agent: browser label review at `/preview`: draft and approved version side by side with sample data, approve or reject in the page ([how](docs/template-approvals.md#reviewing-in-the-browser)) | ✅ |
| Agent: alerts to Slack, Teams or any webhook when a printer errors or goes offline, a job fails or the audit log breaks ([how](docs/alerts.md)) | ✅ |
| Agent: fleet view at `/fleet` with every site's printers on one page, no central server ([how](docs/fleet.md)) | ✅ |
| Agent: failover to a standby agent that holds a copy of every unfinished job ([how](docs/failover.md)) | 🧪 preview |
| Agent: outbound-only mode, SNMP status | 🔜 |

## Roadmap

| Milestone | Scope |
|---|---|
| **M0: Core** (now) | Template model, ZPL compiler, ZPL previewer and linter, CLI |
| **M1: Edge agent** (preview) | Single static Rust binary per site: print queue with store-and-forward, retries, printer status, local REST API, works offline. Next: TLS, printer discovery, richer status |
| **M2: First ERP connector** (preview) | Microsoft Dynamics 365 Supply Chain Management external label service. Next: validation against a live D365 environment |
| **M3: Fleet control plane** | Template registry with versioning and approvals, fleet inventory, audit log of every printed serial |
| **M4: Designer** | Browser-based template designer (TypeScript) on top of the WASM core |
| **M5: More languages and connectors** | Additional printer languages from public specifications, SAP connector, GS1 Digital Link and Data Matrix tooling |

Ideas and priorities are discussed in [GitHub Issues](https://github.com/anoo-ai/anoomark/issues). If you run a mixed fleet and want to shape the roadmap, open an issue or email **geeta@anoo.ai**.

## Architecture

```mermaid
flowchart LR
  ERP[ERP / WMS<br/>D365, SAP, custom] -->|label request| CP[Control plane<br/>templates, fleet, audit]
  CP -->|signed template + job| AG[Edge agent<br/>queue, retry, status]
  AG -->|ZPL / other languages| P1[Printer A]
  AG --> P2[Printer B]
  subgraph core [anoomark-core, native + WASM]
    T[Template] --> B[Bind + validate] --> C[Compile]
  end
  CP -.uses.- core
  AG -.uses.- core
```

| Crate | Purpose |
|---|---|
| [`anoomark-core`](crates/anoomark-core) | Template model, data binding, compilation to printer languages |
| [`anoomark-zpl`](crates/anoomark-zpl) | ZPL parser, linter and SVG preview renderer; Code 128 encoder |
| [`anoomark-check`](crates/anoomark-check) | Preflight check: barcode read-back, quiet zones, label edges, bar widths, GS1 data (MIT OR Apache-2.0) |
| [`anoomark-gs1`](crates/anoomark-gs1) | GS1 element strings and Digital Link URIs: parse, validate, convert (MIT OR Apache-2.0) |
| [`anoomark-uii`](crates/anoomark-uii) | MIL-STD-130 Unique Item Identifiers: build UIIs, write and read ISO/IEC 15434 Data Matrix marks (MIT OR Apache-2.0) |
| [`anoomark-d365`](crates/anoomark-d365) | Dynamics 365 external label service request parsing and simulation |
| [`anoomark-agent`](crates/anoomark-agent) | Edge agent: HTTP API, spool, per-printer queues |
| [`anoomark-cli`](crates/anoomark-cli) | The `anoomark` command-line tool, printer emulator, D365 simulator |

See [docs/architecture.md](docs/architecture.md) for design principles.

## Clean-room development

AnooMark is built only from public specifications (printer programming guides, ISO/IEC symbology standards, GS1 standards) and our own testing. We do not decompile, disassemble or inspect proprietary label software, and we do not accept contributions derived from doing so. See [docs/clean-room.md](docs/clean-room.md).

## License

Copyright (c) 2026 ANOO Intelligence, LLC. AnooMark is dual-licensed (see [NOTICE](NOTICE)):

- **Open source:** [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). Free to use, modify and run, including in production. If you modify it and offer it to others over a network, you share your changes under the same license.
- **Commercial:** for embedding AnooMark in proprietary products or services without AGPL obligations, see [COMMERCIAL.md](COMMERCIAL.md).

**Permissive libraries:** the reusable standards code is being split out under `MIT OR Apache-2.0` so any project can use it. So far: [`anoomark-zpl`](crates/anoomark-zpl) (ZPL parser, linter and SVG preview renderer), [`anoomark-gs1`](crates/anoomark-gs1) (GS1 element strings and Digital Link URIs), [`anoomark-uii`](crates/anoomark-uii) (MIL-STD-130 UIIs) and [`anoomark-check`](crates/anoomark-check) (preflight label check).

**What is open and what is paid:** the whole engine, agent, connector, check and AI tool interface are open source and stay that way; ANOO sells the AI label engineer (bulk migrations, shadow mode, ongoing label work) and commercial licenses. See [docs/open-core.md](docs/open-core.md).

Once we accept outside contributions, they will be accepted under our [Contributor License Agreement](CLA.md), which is what makes the commercial option possible. The CLA includes a commitment that every contribution stays available under an open-source license.

## Contributing

We welcome issues and printer compatibility reports. We are **not accepting outside pull requests yet**; see [CONTRIBUTING.md](CONTRIBUTING.md). Please follow our [Code of Conduct](CODE_OF_CONDUCT.md). How decisions are made: [GOVERNANCE.md](GOVERNANCE.md).

**Security practices:** memory-safe Rust with `unsafe` forbidden, coverage-guided fuzzing of every parser that reads untrusted input ([fuzz/](fuzz/)), `cargo deny` license and advisory checks, an [OpenSSF Scorecard](https://scorecard.dev/viewer/?uri=github.com/anoo-ai/anoomark), and releases with SHA-256 checksums, build provenance attestations and a CycloneDX SBOM per binary. Report vulnerabilities privately: [SECURITY.md](SECURITY.md).

## Security

Please report vulnerabilities privately as described in [SECURITY.md](SECURITY.md). Do not open public issues for security reports.

---

AnooMark is a project of [ANOO Intelligence, LLC](https://anoo.ai). "AnooMark" and the AnooMark logo are trademarks of ANOO Intelligence, LLC; see [TRADEMARKS.md](TRADEMARKS.md). ZPL and other printer language names are trademarks of their respective owners and are used only to describe compatibility.
