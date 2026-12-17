# Failover

Two agents can run as a pair at one site: a **primary** that prints, and a
**standby** on another PC or VM that keeps a copy of every job the primary
has not finished. If the primary dies, the standby prints those copies and
takes new jobs, so no accepted label is lost.

```
  ERP / D365 ──▶ load balancer or DNS health check ──▶ primary ──▶ printers
                         (GET /healthz)                   │ copies + heartbeats
                                                          ▼
                                                       standby ──▶ same printers
```

## How it works

1. The primary copies each job it accepts to the standby before it answers
   the caller (2-second timeout; if the standby is unreachable the job is
   still accepted and copied with the next heartbeat).
2. Every `heartbeat_secs` (default 2) the primary tells the standby which jobs
   have finished, and the standby deletes those copies.
3. If the standby hears nothing for `takeover_after_secs` (default 30), it
   takes over: each copy gets a `job_taken_over` audit record and prints, and
   the standby starts answering `/healthz` with 200 and accepting jobs.
4. A passive agent answers `/healthz` with **503** and refuses jobs with 503.
   Point your load balancer, DNS failover or Cloudflare Tunnel health check at
   `/healthz` so requests go to whichever agent is active.
5. When the primary comes back, its next heartbeat learns that the standby is
   active. It drops the jobs the standby took over (`job_handed_over` in its
   audit log), keeps printing any job the standby never received, and stays
   passive.
6. To hand printing back, an administrator calls
   `POST /v1/failover/release` on the standby once its queue is empty. The
   primary becomes active again within a heartbeat.

## Configuration

Primary:

```toml
[failover]
role = "primary"
peer = "https://standby.plant7.example:8443"
peer_token_file = "standby.token"   # token of a standby user with the `replicate` role
```

Standby (same printer names as the primary):

```toml
[failover]
role = "standby"
takeover_after_secs = 30
replica_dir = "replica"

[[users]]
name = "primary"
roles = ["replicate"]
token_sha256 = "…"   # anoomark-agent new-token --user primary
```

`GET /v1/failover` shows the role, mode, unreplicated jobs and, on the
standby, seconds since the last heartbeat. The fleet view shows
`primary (active)` or `standby (passive)`.

## Limits

- **At least once.** A job the primary was sending when it died may print
  twice: once from the primary, once from the standby's copy. Delivery was
  already at-least-once on a single agent.
- **Split brain.** If the network between the two breaks while both are up,
  the standby takes over while the primary keeps printing its own queue: both
  print until the link returns, and copied jobs can print twice. Put the pair
  on the same network segment as the printers, and keep `takeover_after_secs`
  well above normal network hiccups.
- **Not automatic failback.** Release is a deliberate, audited step.
- Only two agents; templates and users are not copied, so configure both the
  same way (the versioned template store can be copied while both are
  stopped).
