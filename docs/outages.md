# What a print job survives

The agent is built so that a label a system asked for is printed, in order,
through power cuts, crashes, restarts and printer or network outages. This
page says what it is built and tested to do and where the limits are. It is
not a warranty (see [LICENSE](../LICENSE), sections 15 and 16).

| Event | What happens |
|---|---|
| Agent crash or power cut after a job was accepted | The job is still there: it was written to the spool (`spool_dir`, one file per job, written to a temporary file, flushed to disk and renamed) and recorded in the [audit log](audit.md) before the API answered. On restart it prints, with a `job_resumed` record. |
| Crash or power cut while the API is answering | If the answer had not been sent, the caller sees an error and may send the job again. A job is accepted only once its file is on disk. |
| Printer off, unplugged or out of the network | The job retries (0.5 s, 1 s, 2 s, … every 30 s), and later jobs for that printer wait behind it, so a label sequence never prints out of order. After `alert_grace_secs` a `printer_offline` alert goes out. The job is not given up for at least `give_up_after_mins` (default 1440, a day) **and** `max_attempts` tries (default 20); then it moves to `spool/failed/` with a `job_failed` record and alert. |
| Printer reports paper out, head open, ribbon out or pause | The job waits in the spool (not in the printer, where a power cycle would lose it) and these waits never count as attempts. |
| Network cut between D365 and the agent | The agent never received the job, so it cannot hold it. D365 records the failed call in its external service request log, and the label has to be printed again from D365. |
| Agent stopped while sending a job | The job is on disk marked `printing`. On restart it prints again, because a missing label stops a shipment while a duplicate can be thrown away; its `job_resumed` record and the job's `last_error` say it may have printed already, so a serialised label (SSCC, serial number) can be checked. |
| A spool file damaged by a disk fault | It is moved to `spool/unreadable/`, never printed and never silently left behind, with a `spool_unreadable` audit record naming it. |
| A spooled job for a printer that is no longer configured | It stays in the spool with a `job_not_resumed` record, and prints once that printer is configured again. |
| Primary agent lost, with a standby configured | See [failover](failover.md): the standby takes over copies of the jobs the primary had not printed, and the primary does not print them again when it comes back. |

| A new agent version | Before it opens the data, it [backs it up](backup-restore.md), waiting jobs included. |

## Limits

- **At least once, not exactly once.** Printers over raw TCP (port 9100)
  give no acknowledgement that a label came out, so a job cut off while
  being sent can print twice. The agent says so instead of guessing.
- The spool is as safe as the disk under it. If that disk dies, waiting jobs
  die with it unless a [standby](failover.md) holds copies; print them again
  from the ERP. Put `spool_dir` and
  `audit_file` on a local disk, not a network share.
- A job given up stays in `spool/failed/` as the original request; nothing
  deletes it.
