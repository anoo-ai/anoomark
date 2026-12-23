# Spike: offline sync between sites over Eclipse Zenoh

A feasibility test, not a feature. The question: can two AnooMark sites (a
plant and a depot, say) keep each other's audit records, what printed
where and when, through a network cut, peer to peer, with no broker and no
cloud? That is the "disconnected logistics" case: a site that loses its
link must keep printing, and the record must reach the others once the
link is back.

Nothing here is used by the agent, and the main workspace does not build
it, so it adds no dependency to what ships.

## How it works (src/lib.rs, about 200 lines)

- Each site is a Zenoh peer (`mode: peer`, multicast scouting off). It
  listens on a TCP endpoint and dials the peers it is given, again and
  again while they are down.
- A new record is published at once on `anoomark/audit/<site>/<seq>`.
  While the link is cut that message is simply lost.
- Every 300 ms each site asks its peers (`get anoomark/sync/*`) for every
  record they hold and adds what it is missing (anti-entropy). Records
  never change once written, so merging is a set union: no clocks, no
  conflict rules.
- A restarted site starts from the records it kept on disk and numbers on
  from its own last record.

## Results (22-23 Dec 2026, Zenoh 1.10.2, Linux x86_64)

`cargo test` runs two scenarios through a TCP relay we can cut:

| Test | What happens | Result |
|---|---|---|
| `records_written_during_a_cut_reach_the_other_site_after_it` | Plant and depot agree on 3 records; the link is cut; the plant writes 3, the depot 2, and neither sees the other's; the link is restored | Both hold the same 8 records without anyone doing anything, within about 1 s |
| `a_site_that_was_off_catches_up_when_it_comes_back` | The depot powers off; the plant writes 4 records; the depot comes back with what it kept | The depot numbers on correctly and both hold the same 6 records |

Both pass every time (5 runs in a row, 3.7 s for the pair).

## What it costs

- **Size:** a site binary is about 9.4 MB stripped (release), against about
  3 MB for the whole agent today. Zenoh would roughly triple the agent.
- **Dependencies:** about 270 crates, against the agent's tight set.
- **License:** Zenoh is EPL-2.0 OR Apache-2.0, compatible with AGPL-3.0
  through Apache-2.0.

## What it does not do yet

- Catch-up sends every record each time. Fine for thousands, not for years
  of audit log: a real version would exchange per-site high-water marks
  (the hash chain already gives each site a sequence) and send only the
  gap.
- No authentication or encryption between sites. Zenoh supports TLS and
  mutual TLS on its links; a real version must require it.
- Records are not the agent's hash-chained entries; a real version would
  sync those and verify each site's chain on arrival.

## Verdict

Feasible, and simple: the sync logic is small because audit records are
append-only. The cost is size, so if this goes further it belongs in a
separate optional sync process (or a cargo feature off by default), not in
the agent every plant runs.
