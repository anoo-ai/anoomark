# AnooMark

**An open-source label control plane for mixed printer fleets.**
Design a label once, keep it in Git, and print it the same way on any printer, from any ERP, at the edge.

[![CI](https://github.com/anoo-ai/anoomark/actions/workflows/ci.yml/badge.svg)](https://github.com/anoo-ai/anoomark/actions/workflows/ci.yml)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)
[![Commercial license available](https://img.shields.io/badge/commercial%20license-available-green.svg)](COMMERCIAL.md)

> **Status: pre-alpha.** The core compiler and previewer run today. APIs and the template format will change before 1.0.

![A serialized product label rendered by AnooMark's previewer](docs/img/product-serial-4x2.png)

*Rendered by `anoomark preview` from a template, no printer required. Code 128 serial plus a GS1 Digital Link QR code.*

## Why

Warehouses and factories print millions of labels a day, yet labeling is still one of the least modern layers of the supply chain stack:

- **Mixed fleets are the norm.** Sites run printers from several vendors, each with its own command language, and templates get copied and hand-edited per model and per resolution.
- **Labels are business-critical but invisible to engineering.** Templates live on shared drives and desktop tools, not in version control, with no review, no tests and no rollback.
- **Compliance is shifting under everyone's feet.** The move from linear barcodes to 2D (GS1 Digital Link, the 2027 retail "Sunrise" for 2D at point of sale) and digital product passports means every template needs to change, across every site.
- **Printing has to keep working when the network does not.** A label that cannot print stops a dock door.

AnooMark treats labels like code: declarative templates, deterministic compilation, previews in CI, and a lightweight edge agent that sits next to the printers.

## What works today

```bash
# Build
cargo build --release

# Compile a template + data to ZPL for a 203 dpi printer (300 and 600 work too)
anoomark compile examples/templates/product-serial-4x2.json \
  -d examples/templates/product-serial-4x2.data.json -o label.zpl

# Preview any ZPL as a true-to-scale SVG, no printer needed
anoomark preview label.zpl -o label.svg

# Lint ZPL: list commands the previewer does not support or approximates
anoomark lint label.zpl

# Send to a network printer's raw port
anoomark send label.zpl --printer 192.168.1.50:9100
```

| Capability | Status |
|---|---|
| Declarative JSON templates in millimetres, resolution-independent | ✅ |
| Field binding with required/default/length/numeric validation | ✅ |
| Compile to ZPL II with safe escaping of field data (`^FH`) | ✅ |
| ZPL parser (incl. `^CC`/`^CT` prefix changes) | ✅ |
| SVG preview: text, boxes, lines, Code 128, QR | ✅ |
| Code 128 encoder with automatic subset B/C switching | ✅ |
| Data Matrix, rotation, text blocks, stored graphics in preview | 🔜 |
| Core crates build for `wasm32-unknown-unknown` (browser designer, ERP extensions) | ✅ |

## Roadmap

| Milestone | Scope |
|---|---|
| **M0: Core** (now) | Template model, ZPL compiler, ZPL previewer and linter, CLI |
| **M1: Edge agent** | Single static Rust binary per site: print queue with store-and-forward, retries, printer discovery and status, local REST API, works offline |
| **M2: First ERP connector** | Microsoft Dynamics 365 Supply Chain Management external label service |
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
| [`anoomark-cli`](crates/anoomark-cli) | The `anoomark` command-line tool |

See [docs/architecture.md](docs/architecture.md) for design principles.

## Clean-room development

AnooMark is built only from public specifications (printer programming guides, ISO/IEC symbology standards, GS1 standards) and our own testing. We do not decompile, disassemble or inspect proprietary label software, and we do not accept contributions derived from doing so. See [docs/clean-room.md](docs/clean-room.md).

## License

AnooMark is dual-licensed:

- **Open source:** [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). Free to use, modify and run, including in production. If you modify it and offer it to others over a network, you share your changes under the same license.
- **Commercial:** for embedding AnooMark in proprietary products or services without AGPL obligations, see [COMMERCIAL.md](COMMERCIAL.md).

Contributions are accepted under our [Contributor License Agreement](CLA.md), which is what makes the commercial option possible. The CLA includes a commitment that every contribution stays available under an open-source license.

## Contributing

We welcome issues, printer compatibility reports and pull requests. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Please follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## Security

Please report vulnerabilities privately as described in [SECURITY.md](SECURITY.md). Do not open public issues for security reports.

---

AnooMark is a project of [ANOO Intelligence, LLC](https://anoo.ai). "AnooMark" and the AnooMark logo are trademarks of ANOO Intelligence, LLC; see [TRADEMARKS.md](TRADEMARKS.md). ZPL and other printer language names are trademarks of their respective owners and are used only to describe compatibility.
