# Backup and restore

What a site cannot recreate is its approved templates, its audit log and the
labels still waiting to print. The agent protects them in three ways:

- **Before a new version runs.** The first time a different version starts
  on existing data, it makes a backup before it opens anything. If the
  backup fails, the agent does not start, and the install script puts the
  previous version back.
- **By hand or on a schedule**, with `anoomark-agent backup`. It is safe
  while the agent runs.
- **By never overwriting.** Every template change is a new version and the
  old ones stay on disk ([template versions](template-approvals.md)).

## What is in a backup

A folder such as `backups/20261222T074500Z-v0.3.0/`:

| | |
|---|---|
| `agent.toml` | the config |
| `template-store/`, `templates/` | versioned templates, and those of `templates_dir` |
| `audit.jsonl`, `audit.jsonl.head` | the audit log, checked |
| `spool/` | waiting, failed and unreadable print jobs, for reference |
| `manifest.json` | the SHA-256 of every file, the agent version, the reason |

**Not in it:** the API secret (`secret.txt`), peer tokens and TLS keys. Keep
those in your password manager, or create new ones after a loss.

The folder is private to the service account on Linux and inherits the data
folder's permissions on Windows. It holds label data and webhook addresses,
so protect copies the same way. The agent never deletes backups; remove old
ones yourself.

**Copy backups to another machine.** `backup_dir` is on the same disk as the
data by default, and a dead disk takes both.

## Making one

```sh
# Linux
sudo /opt/anoomark/current/anoomark-agent -c /etc/anoomark/agent.toml backup
```

```powershell
# Windows, as Administrator. The config uses relative paths, so go there first.
cd C:\ProgramData\AnooMark
.\anoomark-agent.exe -c agent.toml backup
```

The command checks the copy and prints its folder; it fails, and leaves
nothing behind, if the templates or the audit log are damaged. For a nightly
backup put the same command in cron or Task Scheduler, followed by a copy to
another machine.

## Restoring

1. Stop the agent: `sudo systemctl stop anoomark-agent`, or
   `Stop-Service AnooMarkAgent`. Restore refuses to run beside it.
2. Restore, giving the backup's folder:

   ```sh
   sudo /opt/anoomark/current/anoomark-agent -c /etc/anoomark/agent.toml \
     restore /var/lib/anoomark/backups/20261222T074500Z-v0.3.0
   ```

3. Read what it says, start the agent, and print a test label.

Restore checks the backup first and changes nothing if it is damaged. Then:

- **Templates** go back to the backup. Versions approved since are named in
  the output, and are in the folder set aside.
- **The audit log** is replaced only if the current one is missing or
  damaged, because the current one has newer records. The restore itself is
  recorded (`data_restored`).
- **Print jobs are not queued again**, since most will have printed after
  the backup was made. They are in the backup's `spool/` folder.
- **The config** is not touched; copy `agent.toml` from the backup if you
  need it.
- **Nothing is deleted.** Replaced files stay next to the new ones as
  `….before-restore-<time>`.

## Which problem, which step

| Problem | Do this |
|---|---|
| A template change was wrong | Submit the earlier version's JSON as a new version and approve it ([how](template-approvals.md)). No restore needed. |
| The agent will not start: "does not match its recorded SHA-256" or another template store error | Restore the latest backup. |
| The agent will not start: "audit log line …" | Someone or something changed the log. Keep it as evidence, then restore the latest backup. |
| An upgrade misbehaves | Stop the agent, restore the backup made before the upgrade, then install the earlier version (`install.sh --version v…`, `install.ps1 -Version …`). |
| The PC died | Install on a new one, copy `agent.toml` from your off-site backup, create a new secret, restore, then reprint from the ERP what was waiting. |
| A label file imported over an old one | `anoomark import --force` keeps the old one as `<file>.bak`; without `--force` it does not replace files. |

CI runs these recoveries on every change with the real programs and an
emulated printer: [`scripts/recovery-drill.sh`](../scripts/recovery-drill.sh).
