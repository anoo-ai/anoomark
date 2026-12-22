# Running the agent as a Windows service

On a Windows PC or VM next to the printers, run the agent as a service so it starts with Windows and restarts if it fails.

1. Put the agent and its files in one folder, for example `C:\ProgramData\AnooMark`: `anoomark-agent.exe`, `agent.toml`, and your templates. Use relative paths in `agent.toml` (`spool_dir = "spool"`); the service resolves them next to `agent.toml`.
2. Put the API secret in a file and point `auth_secret_file` at it, because a service does not see your user's environment variables:
   ```toml
   auth_secret_file = "secret.txt"
   ```
3. The service runs as **LocalService**. Give that account modify rights on the folder (spool, log) and read rights on the secret:
   ```powershell
   icacls C:\ProgramData\AnooMark /grant "NT AUTHORITY\LocalService:(OI)(CI)M"
   ```
4. From an Administrator PowerShell:
   ```powershell
   C:\ProgramData\AnooMark\anoomark-agent.exe service install --config C:\ProgramData\AnooMark\agent.toml
   sc.exe start AnooMarkAgent
   ```
   The service starts automatically (delayed start) and restarts after 5 s, 30 s and 60 s if it fails. It logs to `anoomark-agent.log` next to `agent.toml`.
5. To remove it: `anoomark-agent.exe service uninstall`. Queued jobs, templates, the audit log and backups stay. Queued jobs stay in the spool folder and print when the agent runs again.

Use `--name` on `install`, `uninstall` and in `sc.exe` to run more than one agent on a machine.

On Linux, run the agent under systemd instead (a unit file with `Restart=on-failure`).
