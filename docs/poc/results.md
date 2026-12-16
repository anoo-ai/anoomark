# Proof-of-concept results

Test numbers refer to the [test plan](live-poc.md#test-plan).

## 2026-12-16: Windows PC, printer emulator, temporary tunnel

Setup: AnooMark `main` (0a74856) built in release mode on a Windows 11 x64 PC, `anoomark emulate` as the printer, `scripts/poc/start-poc.ps1` with no tunnel token (trycloudflare.com quick tunnel), cloudflared 2026.3.0.

| Test | Result |
|---|---|
| T3 auth (wrong secret 401) | pass, on localhost |
| T4 bad requests (unknown printer 404, unreplaced placeholder 400) | pass, on localhost |
| T5 ZPL layout | pass, on localhost; label saved by the emulator |
| T6 variables layout | pass, on localhost; label saved by the emulator |
| T2 health through tunnel | **fail**: quick tunnels registered with Cloudflare, but their hostnames never resolved (NXDOMAIN; edge answered 530 / error 1016). Not an AnooMark fault. |

Findings fixed in `start-poc.ps1`: a `~/.cloudflared/config.yml` left by another tunnel on the PC breaks quick tunnels, so the script now passes an empty config; and it now checks that the public URL actually reaches the agent before it says so.

Next: repeat T2 to T8 through a named tunnel (`poc.anoo.ai`), then with the real printer.

## 2026-12-16: Windows PC, printer emulator, named tunnel poc.anoo.ai

Setup: AnooMark `main` (66f33ae) release build on the same PC, `anoomark emulate` as the printer, named Cloudflare Tunnel `anoomark-poc` in the anoo.ai account with route `poc.anoo.ai` to `http://localhost:8080`, cloudflared run with an empty config and the token in `TUNNEL_TOKEN`. Connected at 17:36:46 UTC (4 connections).

| Test | Result |
|---|---|
| T2 health through tunnel | pass: 200 in 0.05 to 0.19 s (6 samples) |
| T3 auth (wrong secret 401) | pass, through tunnel |
| T4 bad requests (unknown printer 404, unreplaced placeholder 400) | pass, through tunnel |
| T5 ZPL layout | pass through tunnel with the D365 request sent by curl (LP-230822-T1, 200 queued, label saved by the emulator, POST 0.05 to 0.06 s). `anoomark d365 simulate` itself failed: the CLI was built without TLS. |
| T6 variables layout | pass through tunnel the same way (LP-230822-T2). Same CLI failure. |
| Localhost smoke test | 6 of 6 pass |

Findings fixed afterwards: the CLI now speaks HTTPS (rustls with the ring provider and Mozilla roots), `start-poc.ps1` passes the empty config and an environment-variable token on the named-tunnel path and gained `-PublicUrl` and `-Detach`, and the agent serves a status page at `/` so the public link does not show a bare 404. A Windows PC caches failed DNS lookups, so a hostname created minutes earlier may need `Clear-DnsClientCache`.

Next: rerun `smoke-test.sh` unchanged through `https://poc.anoo.ai`, then the real printer.
