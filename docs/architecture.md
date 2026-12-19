# Architecture and design principles

## Principles

1. **Labels are code.** Templates are plain, declarative files that live in Git, get reviewed in pull requests, and are tested in CI with previews and golden outputs.
2. **Printer-neutral model, printer-specific backends.** Templates describe intent in physical units (millimetres). Backends compile that intent to a printer language for a given resolution. ZPL is first; other languages follow from public specifications.
3. **Edge-first.** Printing must keep working when the WAN or the ERP is down. The edge agent is a single static binary that queues, retries and reports status locally.
4. **One core, many hosts.** `anoomark-core` and `anoomark-zpl` have no OS dependencies and compile to native code and to WebAssembly, so the same compiler runs in the agent, in the cloud, in CI, and in a browser designer.
5. **Deterministic and auditable.** The same template, data and target always produce the same bytes. The control plane can record exactly what was printed, where, and from which template version.
6. **Safe by default.** Field data is escaped so user input cannot inject printer commands. Parsers treat all input as untrusted.

## Components

| Component | Status | Notes |
|---|---|---|
| `anoomark-core` | M0 | Template model, binding, ZPL backend |
| `anoomark-zpl` | M0 | ZPL parser, linter, SVG preview, Code 128 |
| `anoomark-gs1` | preview | GS1 AIs from the GS1 Syntax Dictionary, element strings, Digital Link URIs |
| `anoomark-uii` | preview | MIL-STD-130 UIIs (constructs 1 and 2), ISO/IEC 15434 formats 05, 06, 12 |
| `anoomark-cli` | M0 | compile, preview, lint, send, gs1, uii |
| `anoomark-agent` | M1 preview | HTTP API, durable spool, in-order retry per printer, status |
| `anoomark-d365` | M2 preview | D365 SCM external label service; SAP next |
| Control plane | M3 | Template registry, approvals, fleet inventory, audit |
| Designer | M4 | TypeScript UI over the WASM core |

## Template format

See `examples/templates/` for a complete example. The format is JSON today and will be versioned (`"schema": 1`) before the first release.
