# Live proof of concept: Dynamics 365 to a real Zebra printer

Goal: show AnooMark working end to end on real products, not simulations. A warehouse action in a real Dynamics 365 Supply Chain Management (SCM) environment prints a real label on a real Zebra printer, through the AnooMark agent, over the public internet. We record it on video and keep the logs as evidence.

Until this passes, the README and release notes keep saying "tested against simulated D365 and an emulated printer".

## What the demo proves

| Claim | Evidence we capture |
|---|---|
| D365 SCM's own external label service drives AnooMark, unchanged | D365 *External service request log* showing HTTP 200 from our URL |
| Real hardware, not an emulator | Video of the label coming out of the Zebra; photo of the label |
| Labels survive a printer outage | Printer switched off mid-run, D365 still gets 200, labels print in order when it comes back |
| Small edge footprint | Agent memory and CPU while printing (`/v1/printers`, Task Manager or `ps`) |
| Secure by default | Wrong secret gets 401; agent only listens on loopback, the tunnel is the one way in |

## Stage 1: the same round trip with no printer ($0)

The roadmap's Stage 1 runs this whole plan before any hardware is bought, with the AnooMark emulator standing in for the Zebra. Everything D365 does is real; only the last hop is emulated. It proves D365's own external label service drives AnooMark end to end, and it gives the Stage 2 printer day a known-good setup.

| Step | With a printer | Stage 1, no printer |
|---|---|---|
| Phase A | Zebra on the bench | Skip. Start the emulator instead: `anoomark emulate --listen 127.0.0.1:9100 --out printed`. It saves each label as `.zpl` plus an `.svg` preview and answers `~HS` status requests like a ready printer. |
| Phase B | `start-poc.ps1 -PrinterAddress <ip>:9100 ...` | Same command with `-PrinterAddress 127.0.0.1:9100`. |
| Phase C | D365 trial | Unchanged. |
| Phase D video | Camera on the printer | Screen-record the `printed` folder: each D365 action adds a label file and its preview within about a second. Open the SVG to show the label; scan its barcode from the screen with a phone. |
| T7 outage | Printer off | Stop the emulator (Ctrl+C), receive two lines in D365, show `/v1/printers` `offline` with 2 queued, start the emulator again: both labels arrive in order. |
| Paper-out hold (new) | Open the printer's head | Restart the emulator with `--fault paper-out`: `/v1/printers` shows `error: paper out`, jobs wait in the agent's spool, and they print when the emulator runs without `--fault`. |

Pass for Stage 1: T2 to T10 pass with the emulator, and the result is written up in [results.md](results.md) as "live D365 trial, emulated printer". T1, T11 (latency to paper) and T12 (soak on labels) wait for the printer.

Ideas for the variables layout (T6, T10): turn D365's own ZPL layout into an AnooMark template with `anoomark import examples/d365/license-plate.zpl -o examples/templates/license-plate.json`. Its `$LicensePlateId# Live proof of concept: Dynamics 365 to a real Zebra printer

Goal: show AnooMark working end to end on real products, not simulations. A warehouse action in a real Dynamics 365 Supply Chain Management (SCM) environment prints a real label on a real Zebra printer, through the AnooMark agent, over the public internet. We record it on video and keep the logs as evidence.

Until this passes, the README and release notes keep saying "tested against simulated D365 and an emulated printer".

## What the demo proves

| Claim | Evidence we capture |
|---|---|
| D365 SCM's own external label service drives AnooMark, unchanged | D365 *External service request log* showing HTTP 200 from our URL |
| Real hardware, not an emulator | Video of the label coming out of the Zebra; photo of the label |
| Labels survive a printer outage | Printer switched off mid-run, D365 still gets 200, labels print in order when it comes back |
| Small edge footprint | Agent memory and CPU while printing (`/v1/printers`, Task Manager or `ps`) |
| Secure by default | Wrong secret gets 401; agent only listens on loopback, the tunnel is the one way in |

-style fields become template fields with the same names, so D365's field values bind unchanged.

## Bill of materials

| Item | Choice | Cost |
|---|---|---|
| Printer | Used Zebra GK420d **GK42-202210-000** (USB + Ethernet, 203 dpi, ZPL II). Check the part number: GK42-202510-000 has no Ethernet. | about $90 to $100 with power adapter |
| Labels | 4 x 6 in direct thermal, 1 in core | about $15 to $20 |
| Agent host | The Windows PC we already have. A Raspberry Pi is optional (same agent, `aarch64` or `armv7` release build). | $0 |
| Public HTTPS | Cloudflare Tunnel on anoo.ai (free) | $0 |
| D365 SCM | 30-day subscription-based trial in a new Microsoft 365 tenant ([Microsoft Learn](https://learn.microsoft.com/power-platform/admin/unified-experience/admin-trials)); one 30-day extension | $0 if the Microsoft 365 trial that hosts the tenant is cancelled in time |
| Longer-lived D365 (later) | Microsoft Partner Success Core, includes "Dynamics 365 Partner Sandbox - Operations Application" ([benefits](https://learn.microsoft.com/partner-center/membership/partner-success-core-benefits)) | $925 per year, only when a pilot needs more than 60 days |

Printers that only have USB also work: set `address = "device:/dev/usb/lp0"` on Linux, or share the printer in Windows and set `address = 'device:\\localhost\ShareName'`.

## Setup

```mermaid
flowchart LR
  D[D365 SCM trial<br/>Azure cloud] -- HTTPS POST --> C[Cloudflare edge<br/>poc.anoo.ai]
  C -- tunnel, outbound from site --> A[AnooMark agent<br/>127.0.0.1:8080]
  A -- ZPL over TCP 9100 --> P[Zebra GK420d]
```

The tunnel connects outward from the site, so no inbound firewall port is opened. The agent listens on loopback only.

### Phase A: printer on the bench (day the printer arrives, about 30 minutes)

1. Load labels, power on, hold the feed button until it flashes once to calibrate. (People: plug in the printer and the network cable.)
2. Find the printer's IP: hold feed until it flashes twice to print the configuration label, or check the router's DHCP list. Reserve that IP in the router.
3. From the PC: `anoomark send scripts/poc/printer-setup.zpl --printer <ip>:9100`. This calibrates, sets direct-thermal mode, saves settings and prints the configuration and network labels.
4. `anoomark send examples/product-serial-4x2.zpl --printer <ip>:9100` prints a sample label. Pass: a sharp, scannable barcode.

### Phase B: agent and tunnel (before D365, about 30 minutes)

1. Create the tunnel: Cloudflare dashboard, account that holds anoo.ai, *Networking > Tunnels > Create Tunnel*, name `anoomark-poc`, then *Add route > Published application*: `poc.anoo.ai` to `http://localhost:8080` (the DNS record is added for you). Do not run the dashboard's `cloudflared service install` command; the script runs the tunnel itself. Save the token in `%LOCALAPPDATA%\AnooMark\poc\tunnel-token.txt` on the PC. Never commit it.
2. On the PC, from the repository folder:
   `powershell -ExecutionPolicy Bypass -File scripts\poc\start-poc.ps1 -PrinterAddress <ip>:9100 -PublicUrl https://poc.anoo.ai -Detach`
   It downloads nothing when run from a local build, creates a random secret, writes the agent config, starts the agent and the tunnel, and checks that the public URL answers. `-Detach` leaves both running after the script exits and prints the command to stop them. The token is passed to cloudflared in an environment variable, never on the command line, and `~/.cloudflared/config.yml` is never read. Opening `https://poc.anoo.ai/` in a browser shows a small status page (version, printers, queue).
3. From any other machine: `ANOOMARK_SECRET=<secret> bash scripts/poc/smoke-test.sh https://poc.anoo.ai DOCK-01`. Pass: 6 of 6 checks, and two labels on the printer.

At this point D365's exact request format is already exercised through the real internet path and the real printer, so the D365 day only tests D365's configuration.

### Phase C: D365 SCM trial (start only when Phase B passes, because the 30 days start now)

People steps: sign up for a Microsoft 365 business trial to get a new `*.onmicrosoft.com` tenant (a card is needed on file, set a reminder to cancel), then type any verification codes.

1. Microsoft 365 admin center > *Marketplace* > search **Supply Chain Management** > the free trial offer > start it, and assign the license to the admin.
2. Power Platform admin center > *Environments* > *New*: type **Trial (subscription-based)**, enable Dynamics 365 apps, template **Supply Chain Management**. Deployment takes about an hour.
3. Open the environment, switch to legal entity **USMF** (demo data with warehouse-managed sites).
4. Configure AnooMark as the label service, as in [docs/connectors/d365.md](../connectors/d365.md):
   - *Warehouse management > Setup > Warehouse management parameters*, General tab, License plates: **Use label layouts for license plate labels** = Yes.
   - External service definition `ANOOMARK` with operations `PrintZPL` and `PrintVariables`, instance with Base URL `https://poc.anoo.ai` and the secret, logging *Successes and errors*.
   - *Label printers*: `DOCK-01`, connection type *External label service*.
   - *Label layout* (type License Plate Label): paste [examples/d365/license-plate.zpl](../../examples/d365/license-plate.zpl).
   - *Document routing*, work order type *Purchase orders*, warehouse 24: printer `DOCK-01`, layout from the step above.
   - *Mobile device menu items*: a *Mixed license plate receiving* item with **Print label** = Yes, added to the Inbound menu ([Microsoft Learn](https://learn.microsoft.com/dynamics365/supply-chain/warehousing/print-license-plate-labels-using-label-layouts)).
5. Install the Warehouse Management mobile app on the PC (Microsoft Store) and connect it to the environment.

### Phase D: record the demo

Screen recording of D365 and the mobile app on the left, phone camera on the printer on the right.

1. Open a USMF purchase order for warehouse 24 in D365 (show order number and lines).
2. In the mobile app: Inbound > Mixed LP Receiving > scan or type the order, item and quantity.
3. The label comes out of the Zebra within about 2 seconds. Hold it to the camera; scan it with a phone to show the license plate number matches D365.
4. In D365, open *External service request log*: the request shows HTTP 200.
5. Outage: switch the printer off, receive two more lines, show D365 still logs 200 and `GET /v1/printers` shows `offline` with 2 queued. Switch the printer on: both labels print in order.
6. End card: agent memory and CPU, and "D365 SCM trial, real Zebra GK420d, AnooMark v0.x".

## Test plan

| # | Test | Pass when |
|---|---|---|
| T1 | Printer reachable on 9100 | `anoomark send` prints a label |
| T2 | Health through tunnel | `GET https://poc.anoo.ai/healthz` returns 200 in under 1 s |
| T3 | Auth | wrong secret 401, no secret 401 |
| T4 | Bad requests | unknown printer 404, unreplaced placeholder 400 |
| T5 | ZPL layout | D365-shaped request prints a correct, scannable label |
| T6 | Variables layout | template label prints at the right size |
| T7 | Outage and order | printer off: requests still 200, queue grows; printer on: labels print in submit order |
| T8 | Agent restart | stop the agent with jobs queued; restart; jobs print |
| T9 | Live D365, ZPL | mobile receipt prints; request log shows 200 |
| T10 | Live D365, variables | same with a Variables layout |
| T11 | Latency | D365 action to label out, under 3 s, measured on video |
| T12 | Soak | 200 labels in a row with no loss or duplicates (use a 4 x 2 layout to save labels) |

T1 to T8 run with `scripts/poc/smoke-test.sh` and by hand before D365 exists. T9 to T12 run in the trial. Record pass or fail, date and agent version in `docs/poc/results.md` when run.

## Evidence to keep

- Video (raw and edited), label photos, the D365 request log export, `agent.log`, smoke test output.
- These feed the NSF PESOSE application ("real-printer report"), the README status line and partner conversations.

## After the demo

- Cancel the Microsoft 365 trial before it renews, or keep the D365 trial for its extension.
- Delete or keep the tunnel (it costs nothing; it is inert when cloudflared is stopped).
- Rotate the agent secret if it was ever shown on screen.
