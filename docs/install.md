# Installing and upgrading the agent

One script per platform installs the agent as a service, and the same
script upgrades it. Every download is checked against the release's
`SHA256SUMS`, and an upgrade that does not come back healthy within 30
seconds is rolled back to the previous version.

## Linux and Raspberry Pi (systemd)

```sh
curl -fsSLO https://raw.githubusercontent.com/anoo-ai/anoomark/main/scripts/install/install.sh
less install.sh            # read it first
sudo bash install.sh       # latest release; or --version v0.2.0
```

It installs to `/opt/anoomark/<version>` with `/opt/anoomark/current`
pointing at the version in use, creates the `anoomark` system user, the
config `/etc/anoomark/agent.toml` and a random API secret in
`/etc/anoomark/secret.txt` (only if they do not exist yet), keeps data in
`/var/lib/anoomark`, and installs a hardened systemd unit
([packaging/systemd/anoomark-agent.service](../packaging/systemd/anoomark-agent.service)).
The service user is in the `lp` group for USB printers. It works on x86_64,
64-bit ARM and 32-bit Raspberry Pi OS.

Add your printers to `/etc/anoomark/agent.toml`, then
`sudo systemctl restart anoomark-agent`. Logs: `journalctl -u anoomark-agent -f`.

## Windows (service)

From an Administrator PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/anoo-ai/anoomark/main/scripts/install/install.ps1 -OutFile install.ps1
notepad install.ps1        # read it first
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

It installs to `C:\ProgramData\AnooMark`: `anoomark-agent.exe` and
`anoomark.exe`, earlier versions under `versions\`, `agent.toml` and a random
`secret.txt` readable only by SYSTEM, Administrators and the service account
(LocalService), and registers the `AnooMarkAgent` service (delayed
automatic start, restarts on failure). See also
[windows-service.md](windows-service.md).

## Upgrading

Run the same script again (optionally with `--version` / `-Version`). It
replaces only the binaries; your config, secret, spool, templates and audit
log stay. If the new version does not answer `/healthz` within 30 seconds,
the previous binary is put back and restarted, and the script exits with an
error. The two most recent versions are kept.

## Offline sites

Download the archive and `SHA256SUMS` from the
[releases page](https://github.com/anoo-ai/anoomark/releases) on another
machine, copy them over, and run
`install.sh --archive anoomark-X.Y.Z-<target>.tar.gz --sums SHA256SUMS` or
`install.ps1 -Archive anoomark-X.Y.Z-x86_64-pc-windows-msvc.zip -Sums SHA256SUMS`.

CI installs, upgrades and breaks an upgrade on fresh Linux and Windows
machines for every change (`.github/workflows/install.yml`).
