# Edge benchmark: AnooMark agent on Arm vs a Windows label server

**Question:** can the AnooMark edge agent replace a Windows label/print server with a sub-$150 Arm board (Raspberry Pi class) next to the printers?

**Short answer:** on the measurements below, yes, with a wide margin. The v0.1.0 agent is a 3.1 MB static binary that starts serving in about 5 ms, prints the first label about 17 ms after the process starts, stays under 4 MiB of resident memory while printing 2,000 labels, and spends about a quarter of a CPU-second per 1,000 labels. The current label-server products ask for a Windows machine with 4–8 GB of RAM and 20 GB of disk before the operating system's own 2 GB and 32 GB.

What is measured and what is not is stated plainly below. **No physical Raspberry Pi was used.** The Arm numbers come from real Arm server cores (GitHub's hosted arm64 runners), with cgroup limits to model a small board's CPU and memory budget. The Windows side comes from the vendors' published system requirements, not from running their software.

## Results (AnooMark v0.1.0 release binaries, 2026-12-16)

Measured by [`scripts/edge-bench.sh`](../../scripts/edge-bench.sh) in the [`Edge benchmark` workflow](../../.github/workflows/bench.yml), [run 49806862419](https://github.com/anoo-ai/anoomark/actions/runs/49806862419). Every run downloads the published release archive, checks it against `SHA256SUMS`, and measures exactly the files users get (static musl builds).

| | arm64, full runner | arm64, **1 core, 256 MiB** | arm64, **¼ core, 64 MiB** | x86_64 (reference) |
|---|---|---|---|---|
| Hardware | 4 × Neoverse N2 (real Arm) | same, cgroup-capped | same, cgroup-capped | 4 × Xeon Platinum 8370C |
| Download (release archive) | 2.3 MB | 2.3 MB | 2.3 MB | 2.4 MB |
| Agent binary | 3.1 MB | 3.1 MB | 3.1 MB | 3.4 MB |
| Cold start to `/healthz` (median of 20) | 4.8 ms | 4.8 ms | 5.2 ms | 5.6 ms |
| Cold start to first label printed (median) | 16.6 ms | 17.1 ms | 95.9 ms | 18.9 ms |
| Agent memory idle (RSS) | 2.4 MiB | 2.4 MiB | 2.4 MiB | 2.7 MiB |
| Agent memory peak over 2,000 labels (VmHWM) | 3.9 MiB | 3.9 MiB | 3.9 MiB | 4.4 MiB |
| Jobs accepted per second, sequential | 3,699 | 2,267 | 531 | 3,551 |
| Labels printed per second, end to end ¹ | 137 | 154 | 106 | 137 |
| Agent CPU time per 1,000 labels | 0.24 s | 0.23 s | 0.23 s | 0.23 s |

¹ End to end means: HTTP request, template compiled to ZPL, job written to the disk spool before the API answers, sent over TCP to the printer, spool entry removed. The "printer" is AnooMark's own emulator on the same machine, which also renders every label to SVG; that rendering is what caps this column near 140 labels/s, not the agent. In the capped profiles the emulator shares the same CPU and memory budget, so the ¼-core row includes it.

For scale: an industrial thermal printer at 12–14 inches per second produces roughly 5–7 two-inch labels per second. One agent on a quarter of one core keeps up with more than a dozen such printers running flat out.

**armv7 (32-bit Arm, older Raspberry Pi OS and many industrial gateways)** ran only under `qemu-arm` user emulation on x86_64: all labels printed and the D365 end-to-end demo passes in CI, but the emulator inflates memory (~18 MiB, mostly qemu itself) and times, so no armv7 performance figures are claimed.

## The Windows baseline (published vendor requirements)

| Item | Source | Published requirement |
|---|---|---|
| BarTender (Seagull Scientific), current suite | [BarTender technical specifications](https://www.bartendersoftware.com/product/technical-specifications) | Windows 10/11 or Windows Server 2016–2025, x64 only; **8 GB RAM** minimum for the complete suite; **20 GB disk** (includes logs); .NET Framework 4.8; Microsoft SQL Server (Express bundled) for the system database, Librarian and history features |
| NiceLabel 10 (Loftware), incl. Automation | [NiceLabel 10 system requirements](https://help.nicelabel.com/hc/articles/4414078620817) | Windows 11 or Windows Server 2016–2022 (Server Core not supported); x86 processor, quad-core recommended; **4 GB RAM minimum, 8 GB recommended** (8 GB needed for high-speed printing to several printers); **5 GB disk minimum, 20 GB SSD recommended**; .NET Framework 4.7.2+ |
| Windows Server 2025 (the host OS) | [Microsoft hardware requirements](https://learn.microsoft.com/en-us/windows-server/get-started/hardware-requirements) | 1.4 GHz x64 CPU; **2 GB RAM** (4 GB recommended with Desktop Experience), ECC for physical hosts; **32 GB disk** absolute minimum |
| Windows Server 2025 licence | [Microsoft pricing](https://www.microsoft.com/en-us/windows-server/pricing) | Standard edition **$1,176** suggested MSRP (16-core licence), plus a Client Access Licence for every user or device |

Pages read on 2026-12-16. Label-software licence prices are not published in a comparable form and are left out.

### Side by side

| | AnooMark agent on a small Arm board | Windows label server (vendor minimums) |
|---|---|---|
| CPU architecture | Arm (aarch64, armv7) or x86_64, any Linux | x86/x64 only |
| Memory | under 4 MiB peak measured | 4–8 GB for the label software, on top of Windows' 2 GB |
| Disk | 3.1 MB agent (+1.6 MB CLI), no runtime | 5–20 GB for the label software + 32 GB for Windows |
| Runtime dependencies | none (one static file) | .NET Framework; SQL Server for central features |
| Cold start | ~5 ms to serving, ~17 ms to first label | not published by the vendors |
| Hardware + OS cost | Raspberry Pi 5 2 GB **$77.50** or 4 GB **$110**; Pi 4 2 GB **$67.50** ([Engadget, 5 Dec 2026](https://engadget.com/2332116/raspberry-pi-5-price-increase)); Linux free | a 64-bit x86 PC or VM with 4–8 GB+ RAM, plus a Windows licence (Server Standard $1,176 MSRP + CALs) |

Memory ratio: the agent's measured peak (3.9 MiB) is about **1/1,000 of NiceLabel's 4 GB minimum** and about **1/2,000 of BarTender's 8 GB**. A 1 GB Raspberry Pi 5 ($45) has roughly 250 times the memory the agent used.

**This is not a like-for-like product comparison.** Those vendor figures cover full suites, including a graphical label designer, central database and management tools. The AnooMark agent is the print path: an HTTP API, templates, a crash-safe spool, in-order delivery with retry, printer status, and the Dynamics 365 external label service endpoint. The comparison answers one question: what box must a site provision to run its print path, and what does that box cost?

## Method

`scripts/edge-bench.sh <dir with anoomark and anoomark-agent> [jobs] [cold runs]` needs only bash, curl and coreutils on Linux.

1. **Size:** bytes on disk of both binaries, and of the release archive.
2. **Cold start**, 20 times, each with an empty spool: time from launching the agent process until `GET /healthz` returns 200 (polled through bash's `/dev/tcp`, so no extra process per poll), and until the first label, sent right after it is ready, is written by the printer emulator.
3. **Memory:** `VmRSS` after one idle second, `VmRSS` after the load, and the peak `VmHWM`, from `/proc/<pid>/status`.
4. **Throughput:** 1,000 template jobs sent by a single `curl` process over a keep-alive connection, first one at a time and then 8 in flight. Reported: jobs accepted per second, labels printed per second end to end, and the agent's own CPU time (user + system, from `/proc/<pid>/stat`) per 1,000 labels. The table above shows the sequential run; the 8-in-flight numbers are in the workflow summary.

The capped profiles run the whole script, agent and emulator together, in a systemd scope with `CPUQuota` and `MemoryMax` (swap off), so the reported cgroup limits are the job's own.

Reproduce on any Linux box, including a real Raspberry Pi:

```sh
curl -LO https://github.com/anoo-ai/anoomark/releases/download/v0.1.0/anoomark-0.1.0-aarch64-unknown-linux-musl.tar.gz
tar xzf anoomark-0.1.0-aarch64-unknown-linux-musl.tar.gz
git clone https://github.com/anoo-ai/anoomark && cd anoomark
bash scripts/edge-bench.sh ../anoomark-0.1.0-aarch64-unknown-linux-musl 1000 20
```

## Limits of this benchmark

- **No physical Raspberry Pi or Arm gateway was measured.** A cgroup cap limits CPU *time*, not per-core speed: a Neoverse N2 core is several times faster than a Pi 5's Cortex-A76 and much faster than a Pi Zero 2 W's Cortex-A53. Even assuming a core 10 times slower, 0.23 s of CPU per 1,000 labels becomes about 2.3 s, i.e. hundreds of labels per second per core, still far above what printers consume. That is an estimate, not a measurement. Results from real boards are welcome as issues.
- Storage: runners use fast SSDs. On an SD card, spool writes (one small file per job) will be slower; this has not been measured.
- The printer is the AnooMark emulator, not a physical printer, and the labels are one template (a 4×2 in product/serial label with text, a Code 128 barcode and a QR code).
- The Windows side is published minimum requirements, not a measurement of those products. Their actual footprint may be lower or higher; their vendors do not publish per-job CPU or cold-start figures, and we did not run or inspect their software (see [clean-room policy](../clean-room.md)).
- No long soak test (days) or large spool backlog yet.
