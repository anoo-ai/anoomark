First tagged release of AnooMark, an open-source label control plane for mixed printer fleets.

**Status: pre-alpha.** Everything below has been tested against simulated Dynamics 365 requests and the AnooMark printer emulator, not yet against a live D365 environment or physical printers. APIs and the template format will change before 1.0.

### What's inside
- `anoomark`: compile declarative label templates to ZPL, preview ZPL as SVG, lint it, send it to a printer, run a printer emulator, simulate D365 label requests.
- `anoomark-agent`: edge agent with an HTTP API, durable on-disk spool, in-order delivery with retry, printer status, and the Dynamics 365 SCM external label service endpoint.

### Downloads
| File | Runs on |
|---|---|
| `*-x86_64-unknown-linux-musl.tar.gz` | Linux x86_64 (static, any distribution) |
| `*-aarch64-unknown-linux-musl.tar.gz` | Linux 64-bit ARM: Raspberry Pi 3/4/5 with a 64-bit OS, ARM gateways and VMs |
| `*-armv7-unknown-linux-musleabihf.tar.gz` | Linux 32-bit ARM: Raspberry Pi with 32-bit Raspberry Pi OS, ARM gateways |
| `*-aarch64-apple-darwin.tar.gz` / `*-x86_64-apple-darwin.tar.gz` | macOS |
| `*-x86_64-pc-windows-msvc.zip` | Windows |
| `anoomark-*.cdx.json`, `anoomark-agent-*.cdx.json` | CycloneDX 1.5 software bill of materials for each binary |

Verify a download with `sha256sum -c SHA256SUMS --ignore-missing`, or its provenance with `gh attestation verify <file> --repo anoo-ai/anoomark`.

The agent binary is about 3 MB and uses a few MiB of memory; see [docs/edge-footprint.md](https://github.com/anoo-ai/anoomark/blob/main/docs/edge-footprint.md). ARM builds are tested on GitHub's native arm64 runners (aarch64) and under qemu emulation (armv7), not yet on a physical board.

Full changes: [CHANGELOG.md](https://github.com/anoo-ai/anoomark/blob/main/CHANGELOG.md). License: AGPL-3.0-only, with a [commercial license](https://github.com/anoo-ai/anoomark/blob/main/COMMERCIAL.md) available.
