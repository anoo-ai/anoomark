# Printer testing

An emulator shows what a label should look like. Only a printer shows
whether it prints. This page is the test, and the record of who passed it.

## Results

| Printer | Firmware, dpi | Connection | AnooMark | Date | Result |
|---|---|---|---|---|---|
| **No physical printer tested yet** | | | | | |

Everything published so far, including the live Dynamics 365 runs in
[poc/results.md](poc/results.md), used `anoomark emulate`. No further version is
released until at least one physical printer has passed
([releasing.md](releasing.md)).

## The test

Use the release build. Note the printer's model, firmware (`~HI`, or its
configuration label), dpi, connection and label stock.

| # | Do | Pass when |
|---|---|---|
| P1 | Compile and print the ten labels in [`examples/labels`](../examples/labels) at the printer's dpi | Each prints complete, at the right size (measure: within 1 mm), with nothing cut off |
| P2 | Scan every barcode with a hand scanner and a phone | Every one reads as the data in its `.data.json` file |
| P3 | Compare each print with `anoomark preview` | Differences are written down; none changes the content |
| P4 | Print 100 labels through the agent | 100 labels, in order, none missing or double |
| P5 | Open the head, then take the labels out, with jobs waiting | `/v1/printers` shows the fault; the jobs wait and then print in order |
| P6 | Switch the printer off in the middle of a run, then on | Remaining labels print in order; note any duplicate |
| P7 | `kill -9` the agent (or end it in Task Manager) in the middle of a run, then start it | As P6, with `job_resumed` in the audit log |
| P8 | Pull the network cable for ten minutes | As P6, and an alert was sent |
| P9 | Print accented and non-Latin text your labels use | It prints as in the preview |

Record each line, failures included, in `docs/poc/results.md` with photos of
the prints next to their previews, and add a row to the table above.

You tested a printer yourself? Please send a
[printer compatibility report](https://github.com/anoo-ai/anoomark/issues/new?template=printer.yml).
