AnooMark is an open-source label control plane for mixed printer fleets: design a label once, keep it in Git, and print it the same way on any printer, from any ERP, at the edge.

**Status: pre-alpha.** APIs and the template format will change before 1.0.

> **Before you rely on this:** it is pre-release software with no warranty, to the extent the law allows. Print test labels on your own printers and keep your current way of printing until you have. Demos use an emulated printer. [Using AnooMark safely](https://github.com/anoo-ai/anoomark/blob/main/docs/safe-use.md) · [Printer test results](https://github.com/anoo-ai/anoomark/blob/main/docs/printer-testing.md) · [If something goes wrong](https://github.com/anoo-ai/anoomark/blob/main/SUPPORT.md)

### Highlights
- **Live Dynamics 365.** A free Dynamics 365 Supply Chain Management trial printed through the AnooMark agent using only D365's standard external label service setup: a ZPL layout and a variables layout from the browser, and a license plate label sent by D365 on its own during purchase-order receiving in the Warehouse Management mobile app. The printer was the AnooMark emulator; a physical Zebra run is next. Evidence and setup: [docs/poc/results.md](https://github.com/anoo-ai/anoomark/blob/main/docs/poc/results.md).
- **Label governance.** Template versions with four-eyes approval, named users with roles, a tamper-evident audit log of every accepted, printed and failed label, and a review page that shows the draft next to the approved label.
- **Operations.** Webhook alerts (JSON, Slack, Teams), a fleet view of every site's printers, a primary/standby failover pair, printer status, HTTPS, USB printers, and install and upgrade scripts for Linux, Raspberry Pi and Windows with checksum checks and automatic rollback.
- **Real-world labels.** Preview and `anoomark import` of ZPL from other systems: Code 39, ITF-14, PDF417, MaxiCode, Aztec, Data Matrix, GS1-128, shapes, printer fonts, stored graphics and stored formats. 19 real carrier labels (UPS, FedEx, USPS, DHL, DPD, GLS, Amazon Shipping and others) and ten industry labels import and compile back identical dot for dot, and every barcode on them is read back by an independent decoder in CI.
- **Supply chain.** Fuzzed parsers, OpenSSF Scorecard, and a CycloneDX SBOM per binary.

**Upgrading from 0.1.0:** an agent with no users and no shared secret now refuses requests not addressed to localhost. Set a secret or users before exposing it on a network.

### Downloads
| File | Runs on |
|---|---|
| `*-x86_64-unknown-linux-musl.tar.gz` | Linux x86_64 (static, any distribution) |
| `*-aarch64-unknown-linux-musl.tar.gz` | Linux 64-bit ARM: Raspberry Pi 3/4/5 with a 64-bit OS, ARM gateways and VMs |
| `*-armv7-unknown-linux-musleabihf.tar.gz` | Linux 32-bit ARM: Raspberry Pi with 32-bit Raspberry Pi OS, ARM gateways |
| `*-aarch64-apple-darwin.tar.gz` / `*-x86_64-apple-darwin.tar.gz` | macOS |
| `*-x86_64-pc-windows-msvc.zip` | Windows |
| `anoomark-*.cdx.json`, `anoomark-agent-*.cdx.json` | CycloneDX 1.5 software bill of materials for each binary |

Install as a service with [scripts/install](https://github.com/anoo-ai/anoomark/blob/main/docs/install.md). Verify a download with `sha256sum -c SHA256SUMS --ignore-missing`, or its provenance with `gh attestation verify <file> --repo anoo-ai/anoomark`. ARM builds are tested on GitHub's native arm64 runners (aarch64) and under qemu (armv7), not yet on a physical board.

Full changes: [CHANGELOG.md](https://github.com/anoo-ai/anoomark/blob/main/CHANGELOG.md#020---2026-12-18). License: AGPL-3.0-only, with a [commercial license](https://github.com/anoo-ai/anoomark/blob/main/COMMERCIAL.md) available.
