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

## 2026-12-18: live D365 trial, emulated printer

Setup: a free Dynamics 365 Supply Chain Management trial environment (Power Platform "Trial (subscription-based)", version 10.0.2790.135, Contoso demo data, legal entity USMF). AnooMark agent v0.1.0 and `anoomark emulate` on the same Windows PC as before, reached through the named tunnel `https://poc.anoo.ai`.

D365 configuration, all through the standard UI:

- External service definition `ANOOMARK`, operation `PrintZPL`: `POST /v1/connectors/d365/print`, raw body `{ "printer": "$label.printer$", "zpl_base64": "$label.body:base64$" }`, header `Authorization: Bearer $auth.secret$`, set as the print operation of the label print service.
- External service instance `ANOOMARK-POC`: base URL `https://poc.anoo.ai`, request logging on for successes and errors.
- Label printer `DOCK-01`, connection type External label service, instance `ANOOMARK-POC`.
- Trigger: Warehouse management parameters > Reports > Custom labels set to "On all forms", then Inventory locations > Options > Print Locations with Microsoft's demo layout "Custom Label" (data source `CustomLocations`) and printer `DOCK-01`. This prints from the browser, so no Warehouse Management mobile app is needed for the first test. Document routing for purchase-order receiving (warehouse 24, demo layout "License plate") is also set up for a later mobile receiving test.

| Test | Result |
|---|---|
| T3 auth through D365 | pass: the first print reached the agent and got **401 Unauthorized** because the secret had not been saved in D365 (the request log showed `Authorization: Bearer` with nothing after it) |
| T9 live D365 ZPL | **pass**: after the secret was saved, D365's request log shows **HTTP 200** at 08:53:38 UTC. The agent accepted job `00f3751f-…` at 08:53:36.895 UTC and the emulator printed it on `DOCK-01` 33 ms later. |
| T10 variables layout | pass later the same day, see below |

What D365 actually sent, decoded from `zpl_base64`:

```
CT~~CD,~CC^~CT~
^XA~TA000~JSN^LT0^MNM,0^MTT^PON^PMN^LH0,0^JMA^PR8,8~SD15^JUS^LRN^CI27^PA0,1,1,0^XZ
^XA
^MMT
^PW831
^LL609
^LS0
^FT40,59^A0N,28,28^FH\^CI28^FDLocation^FS^CI27
^FT19,148^A0N,42,43^FH\^CI28^FDLocationID: ^FS^CI27
^FT230,148^A0N,42,43^FH\^CI28^FD11 ^FS^CI27
^BY3,3,180^FT116,525^BCN,,Y,N
^FH\^FD^FS
^PQ1,0,1,Y^XZ
```

The emulator saved it as two documents: D365's printer setup header (draws nothing) and the label itself, which reads "Location" and "LocationID: 11".

Findings:

- The Code 128 barcode in Microsoft's demo "Custom Label" layout has an empty data field (`^FD^FS`), and the location ID arrives with a trailing space. Both come from the demo layout, not from AnooMark. Our own example layouts fill the barcode.
- D365 never shows a saved authentication secret back, so the only way to check it is a print: a 401 in the request log means the secret is missing or wrong.
- The session timeout in D365 can silently drop an unsaved secret. Paste it and save straight away.
- A split header plus label is normal for D365 ZPL; printers and the emulator handle it as two jobs in one request.

Next: a `PrintVariables` operation for T10, mobile receiving with the license plate layout, then the same run on a real Zebra printer when one is available.

### Later the same day: our own ZPL layout and a variables layout (T10)

Two more layouts were printed from the same Inventory locations page, location 11 in warehouse 11:

| Test | Result |
|---|---|
| ZPL layout `AM-LOC-ZPL` (our own ZPL in D365, Code 128 and QR from location fields) | **pass**: request log HTTP 200 at 09:08:55 UTC; agent accepted and printed in 14 ms. The barcode now carries `11-11` and the QR `11/11`, so D365 filled every field. |
| T10 variables layout `AM-LOC-VARS` (template `product-serial-4x2` kept in AnooMark) | **pass**: operation `PrintVariables`, request log HTTP 200 at 09:14:08 UTC; agent accepted job `b91125dd-…` and printed in 30 ms. The agent compiled its own template: "Location 11", Code 128 `11-11` and a GS1 Digital Link QR. |

The variables layout uses D365's system variables (`LabelFile` = `product-serial-4x2`, `Quantity` = 1) and four data variables (`product`, `sku`, `gtin`, `serial`). The GTIN is a fixed sample value and the location stands in for a product, because the trial's location data source has no item fields; this proves the path, not a real product label.

Findings:

- D365 needs a **Variable label layout template** on the service definition to build the body for a variables layout. With it empty, D365 said "1 label(s) sent to printer" but never called the service (no request log row, nothing at the agent). The working template is now in [`examples/d365/variable-label-layout-template.txt`](../../examples/d365/variable-label-layout-template.txt) and the connector guide.
- D365's `{{Row ...}}` loop leaves a trailing comma, so the template ends with a fixed `"source": "d365"` entry to keep the JSON valid.
- The agent does not log requests it rejects (401, 400, 404), so on the PC side a rejected request leaves no trace; only D365's request log shows it. Logging rejections at the agent is a follow-up.
- The environment's web client sometimes hung on the loading screen for a minute or more after a save; it recovered on its own.

Next: mobile receiving with the license plate layout (needs the free Warehouse Management app and a warehouse worker), then a real Zebra printer when one is available.

### Later the same day: mobile receiving prints a license plate label

The real warehouse flow, with no manual print step: Microsoft's Warehouse Management app 4.2.2.0 for Windows (free, Microsoft Store) on the same PC, user-based Microsoft Entra sign-in through Microsoft's global app (`"AuthCloud": "AzureGlobal"`, no app registration), connection to legal entity USMF.

D365 setup: the admin user is linked to demo worker Julia Funderburk, whose mobile device user `24` (warehouse 24) was made the default user; the **Purchase Receive** menu item (Purchase order item receiving, Generate license plate = Yes) got **Print label = Yes**; document routing for purchase-order work in warehouse 24 prints Microsoft's demo "License plate" layout on `DOCK-01`. Test order `00000125`: 10 x A0001 (HDMI 6' Cables) into warehouse 24.

| Test | Result |
|---|---|
| Mobile receiving (Inbound > Purchase Receive, PO 00000125, item A0001, qty 10) | **pass**: the receipt registered, D365 generated license plate `000USMF-0000000055` and sent the label by itself. The agent accepted job `f7da6bc1-…` at 10:19:48.685 UTC and printed it on `DOCK-01`. |

The label as printed by the emulator: "License plate label", "Item: A0001", "Qty: 10.00", and a Code 128 barcode carrying `000USMF-0000000055`.

![The license plate label as AnooMark previews it](../img/d365-license-plate-preview.png)

The first preview of this label ran "Item:" into "A0001" because every character of font 0 had the same width; the preview now uses per-character widths, and this exact ZPL is a regression test (`crates/anoomark-zpl/tests/d365_capture.rs`).

Findings:

- The first tap on Inbound returned "Server request failed with http error code 500" from D365; Reconnect fixed it. A blank app window also needed a restart once. Both are trial-environment hiccups, not AnooMark.
- The app shows a "Usage terms" screen on first connect, which the signed-in user has to accept.

With this, the D365 side of the proof of concept is complete on the emulator: browser-triggered ZPL, variables layout and mobile receiving all print through `https://poc.anoo.ai`. What remains is the same run on a physical Zebra printer.
