# Pilot: AnooMark for Dynamics 365 on one Windows PC

> **Pre-release, not yet open to customers.** Pilot installs open with release
> v0.3.0, the first with automatic backups before a new version runs and
> template restore ([backup-restore.md](../backup-restore.md),
> [releasing.md](../releasing.md)). That release waits on a real-printer test.
> Until then the script refuses every release and runs only on a local build
> (`-BinDir`, below) for our own testing. AnooMark is provided as is, without
> warranty of any kind (see [LICENSE](../../LICENSE)). Check every label before
> production use.

One command sets up a pilot on a Windows PC at the plant. It downloads the
latest release and checks it against the release's `SHA256SUMS`, starts the
agent and prints a test label. Then it opens an HTTPS tunnel so Dynamics 365
Supply Chain Management can reach the agent. No Rust toolchain, Docker or
admin rights are needed, and nothing is installed as a service.

## 1. Run it

From a normal PowerShell window:

```powershell
irm https://raw.githubusercontent.com/anoo-ai/anoomark/main/scripts/poc/start-poc.ps1 -OutFile start-poc.ps1
```

Read the script first, then:

```powershell
powershell -ExecutionPolicy Bypass -File .\start-poc.ps1 -PrinterAddress 192.168.1.50:9100
```

- **No printer yet:** leave out `-PrinterAddress`. The printer emulator stands in
  and saves every label as `.zpl` and `.svg` in `%LOCALAPPDATA%\AnooMark\poc\printed`.
- **First test without D365:** add `-NoTunnel`. It prints the test label and stops.
- **Keep it running** after the window closes: add `-Detach`.
- **Pin a version:** add `-Version 0.3.0`. Versions older than v0.3.0 are refused.
- **Our own testing before v0.3.0:** build main (`cargo build --release -p anoomark-cli -p anoomark-agent`)
  and add `-BinDir <checkout>\target\release`. The script warns that this is a test build.
- **Stable address:** create a named Cloudflare Tunnel and pass `-TunnelToken`
  and `-PublicUrl`. Without a token it uses a temporary `trycloudflare.com`
  URL, which is fine for a first try but changes on every run.

The script stops with an error if the release is older than v0.3.0, if the download's checksum does not match, if
the agent refuses the test label, or if the label does not reach the emulator.

## 2. What it prints

The test label says `AnooMark pilot test`, the printer name, and a run id such
as `PILOT-20261223-203212`, and has a Code 128 barcode of that run id. It goes
through the agent's D365 endpoint in the same shape D365 sends, so a test
label that prints means the D365 path works up to the printer.

## 3. Connect Dynamics 365

At the end, the script prints the three values D365 needs:

| D365 field | Value |
|---|---|
| External service instance, Base URL | the tunnel's `https://` URL |
| Authentication secret | the contents of `%LOCALAPPDATA%\AnooMark\poc\secret.txt` |
| Label printer name | `DOCK-01` (change it with `-PrinterName`) |

Then set up the external service, printer, label layout and document routing
as in [Phase C of the live proof of concept](live-poc.md#phase-c-d365-scm-trial-start-only-when-phase-b-passes-because-the-30-days-start-now)
and [docs/connectors/d365.md](../connectors/d365.md). Receive a license plate in
the Warehouse Management app, and the label prints.

## 4. What to send back after the pilot

- `%LOCALAPPDATA%\AnooMark\poc\agent.log` and the D365 *External service request log* (successes and errors).
- Photos of a few printed labels, or the `printed` folder when on the emulator.
- Never send `secret.txt` or `tunnel-token.txt`.

## Limits of this setup

- It runs as a normal process, not a service. For a permanent install, use
  [the service installer](../install.md).
- One PC, and one printer per run. Add more `[[printers]]` to
  `%LOCALAPPDATA%\AnooMark\poc\agent.toml` by hand.
- As of 23 Dec 2026 no release meets the v0.3.0 minimum, and the pilot path has
  been tested only with the printer emulator, not a real Zebra.
