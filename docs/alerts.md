# Alerts

The agent can call a webhook when something needs a person:

| Event | When |
|---|---|
| `printer_error` | a printer reports a problem (paper out, head open, ribbon out, paused) for `alert_grace_secs` |
| `printer_offline` | a printer cannot be reached for `alert_grace_secs` |
| `printer_recovered` | a printer that was in error or offline is back |
| `job_failed` | a job gave up after `max_attempts`, and no sooner than `give_up_after_mins` (default a day) after it was accepted |
| `audit_broken` | the [audit log](audit.md) refused a record, so the agent refuses jobs (at most one alert per 10 minutes) |

A printer that blips (offline for a few seconds, then back) does not page
anyone: the state must hold for `alert_grace_secs` (default 60).

## Configuration

```toml
site = "plant-7 dock"      # names this agent in alerts

[[alerts]]
url = "https://hooks.slack.com/services/…"   # Slack or Teams incoming webhook
format = "text"                               # {"text": "AnooMark plant-7 dock: printer DOCK-01: paper out"}

[[alerts]]
url = "https://ops.example.com/anoomark"      # your own endpoint
format = "json"                               # the default
events = ["job_failed", "audit_broken"]       # default: all
auth_header_env = "OPS_WEBHOOK_AUTH"          # sent as the Authorization header, e.g. "Bearer …"
```

A JSON alert looks like:

```json
{"event":"printer_error","site":"plant-7 dock","printer":"DOCK-01","message":"printer DOCK-01: paper out","time_ms":1797523200000}
```

Each alert is tried three times (now, after 2 s and after 10 s), then
dropped with a warning in the agent's log; alerts never hold up printing.
Webhook URLs often contain a secret (Slack's do), so treat `agent.toml`
accordingly; the agent does not write the URL to its log.
