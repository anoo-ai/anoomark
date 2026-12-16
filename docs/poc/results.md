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
