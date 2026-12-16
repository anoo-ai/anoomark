# Edge footprint

AnooMark's edge agent is meant to run on small, cheap hardware next to the printers: a Raspberry Pi class board, an industrial ARM gateway, or an old PC. This page records how big it is and how much memory it uses, and how those numbers were measured, so anyone can reproduce them.

## Release binaries

Every release ships static Linux binaries (musl, no glibc or OpenSSL needed), so one file runs on any distribution:

| Target | Typical hardware |
|---|---|
| `x86_64-unknown-linux-musl` | PCs, servers, x86 industrial gateways |
| `aarch64-unknown-linux-musl` | Raspberry Pi 3/4/5 and Zero 2 W with a 64-bit OS, ARM gateways, ARM cloud VMs |
| `armv7-unknown-linux-musleabihf` | Raspberry Pi 2/3/4 with 32-bit Raspberry Pi OS, many ARM industrial gateways |
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | macOS (development) |
| `x86_64-pc-windows-msvc` | Windows PCs |

## Measurements

For cold start, throughput, CPU per label, small-board CPU and memory caps, and a comparison with Windows label servers, see the [edge benchmark](benchmarks/edge-benchmark.md).

Measured with [`scripts/edge-footprint.sh`](../scripts/edge-footprint.sh): start the printer emulator and the agent, read the agent's idle memory, send 500 template jobs (compile to ZPL, spool to disk, print in order) one after another with `curl`, then read memory again. RSS is the resident set size from `/proc/<pid>/status`; peak is `VmHWM`.

Release build of v0.1.0 (static musl, thin LTO, stripped), measured on 2026-12-15:

| Target | How it ran | Agent binary | CLI binary | Agent RSS idle | Agent RSS after 500 jobs |
|---|---|---|---|---|---|
| x86_64 | natively on an x86_64 Linux VM | 3.4 MB | 1.8 MB | 2.6 MiB | 3.1 MiB |
| aarch64 | **natively on a GitHub-hosted arm64 runner** (real Arm hardware; glibc build, 300 jobs) | 3.2 MB | 1.6 MB | 4.1 MiB | 4.6 MiB |
| aarch64 | under `qemu-aarch64` user emulation | 3.1 MB | 1.6 MB | 15.5 MiB * | 18.3 MiB * |
| armv7 | under `qemu-arm` user emulation | 3.0 MB | 1.6 MB | 14.3 MiB * | 15.0 MiB * |

\* Under qemu-user the figure includes the emulator's own memory, so it is an upper bound, not the agent's real footprint. The emulated runs prove that the ARM binaries start, accept jobs, compile and print all 500 labels, and pass the D365 end-to-end demo. Timings under emulation say nothing about real hardware and are not reported.

CI runs the full test suite, the D365 demo and this measurement on GitHub's native arm64 runners (real Arm hardware) on every pull request; the numbers are in the job summary of the `test + footprint (linux arm64, real hardware)` job. That job uses the ordinary glibc build (dynamically linked), whose resident memory includes the shared C library; the static musl release binary is expected to be slightly smaller, as on x86_64.

## What has not been measured yet

- A physical Raspberry Pi or ARM gateway. The arm64 server runner shows the agent stays within a few MiB on real Arm hardware, but a board with less memory and slower storage has not been measured. armv7 has only run under emulation.
- A real printer or a live Dynamics 365 environment. All runs above use the AnooMark printer emulator and simulated D365 requests.
- Long-running soak tests (days) and large spool backlogs.

Reports from real hardware are very welcome: run `bash scripts/edge-footprint.sh <dir with the binaries> 500` and open an issue with the output.
