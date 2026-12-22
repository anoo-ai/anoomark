# Audit trail

The agent keeps an append-only record of every label it accepts, prints or
gives up on. Regulated sites (medical devices, pharma, food, aerospace) are
asked "who printed this label, from which template version, when, and on
which printer?" The audit log answers that, and shows whether anyone has
edited it since.

## Where it is

`audit_file` in `agent.toml`, `audit.jsonl` by default (relative paths
resolve from the agent's working directory; the Windows service uses the
config file's folder). One JSON record per line:

```json
{"seq":2,"time_ms":1797523200000,"event":"job_printed","job":"5f0c…","printer":"DOCK-01","template":"shipping-4x6","content_sha256":"9b1e…","copies":1,"prev":"c41a…","hash":"77d0…"}
```

| Field | Meaning |
|---|---|
| `seq` | 1, 2, 3, … with no gaps |
| `time_ms` | milliseconds since the Unix epoch (UTC) |
| `event` | `job_accepted`, `job_printed`, `job_failed`, `job_dropped` (accepted but could not be spooled), `job_resumed` (found in the spool at start-up; `detail` says so when the agent stopped while sending it, so it may print twice), `job_not_resumed` (spooled for a printer no longer configured; left in the spool), `spool_unreadable` (a spool file that is not a job, moved to `unreadable/`), `data_restored` (templates were [restored from a backup](backup-restore.md)), `template_draft_created`, `template_approved`, `template_rejected` |
| `actor` | the API user who asked, once users are configured |
| `job`, `printer` | the print job and its printer |
| `template`, `version` | the template and version the label was compiled from, if any |
| `content_sha256` | SHA-256 of one copy of the exact bytes sent to the printer |
| `copies` | copies in the job (absent for jobs spooled by versions before 0.2) |
| `detail` | the error, for `job_failed` |
| `prev`, `hash` | the hash chain, below |

## How tampering shows

`hash` is the SHA-256 of the record's own JSON with `hash` set to `""`.
Every record also carries the previous record's hash in `prev` (64 zeros
for the first). Changing, inserting or deleting a line breaks the chain from
that line on, and `GET /v1/audit/verify` names the first broken line:

```json
{"ok": false, "error": "audit log line 2: hash mismatch"}
```

The agent also keeps the last record's number and hash in `audit.jsonl.head`, and refuses to start if the log ends before it, so records cut from the end while the agent was stopped are caught too.

This makes edits evident, not impossible: someone who can write the file
can rewrite the whole chain. To pin it, copy `last_hash` from
`/v1/audit/verify` somewhere the agent's host cannot write (a ticket, the
ERP, a daily email). Signed checkpoints and shipping the log off the box are
on the roadmap.

The agent refuses to start on a broken log, and never repairs one. The only
exception is a half-written last line left by a power cut, which it cuts off
before appending.

## Order of writes

The `job_accepted` record is written first, then the job goes to the
spool. If the record cannot be written, the request fails with 503 and
nothing is spooled, so nothing prints untraced; if the spool write fails
after it, a `job_dropped` record follows. Jobs found in the spool at start-up
(left by a crash, or by an older version) get a `job_resumed` record before
they print. If a failed write to the log cannot be taken back, the agent
stops accepting jobs rather than extend a damaged chain. `job_printed` is
written after the printer accepted the bytes; if the agent crashes between
the two, the job prints again on restart (delivery is at least once) and
the log shows two `job_printed` records for it.

## Reading it

```sh
curl -H "Authorization: Bearer $ANOOMARK_SECRET" "http://127.0.0.1:8080/v1/audit?after=0&limit=100"
curl -H "Authorization: Bearer $ANOOMARK_SECRET" http://127.0.0.1:8080/v1/audit/verify
```

`after` is the last `seq` you already have; `limit` is at most 1000.
Because the file is JSON Lines, `jq`, Excel's Power Query and most log
shippers read it directly.
