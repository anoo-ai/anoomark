# Preflight check

`anoomark check` looks at a label before it prints and says whether it will work: every barcode scans as the right data, nothing is cut off, the clear space around each barcode is clear, bars are thick enough to print, and GS1 data is valid.

```bash
# Any ZPL: from AnooMark, D365, BarTender, NiceLabel, Loftware or a carrier
anoomark check label.zpl

# An AnooMark template with its data
anoomark check examples/labels/gs1-pallet-sscc.json -d examples/labels/gs1-pallet-sscc.data.json

# JSON report, for scripts, CI and AI agents
anoomark check label.zpl --json
```

The command exits with status 1 when the label has errors, so it can gate a CI pipeline or an approval.

```
101.6 x 195.6 mm at 203 dpi: 2 barcode(s), 1 read back correctly; 1 error(s), 2 warning(s)
error [unreadable] GS1-128 "42053238" does not scan: an independent decoder could not read it from the printed dots
warning [quiet_zone] GS1-128 "42053238" needs 5 mm of clear space (10 modules) around it, but lines or graphics intrude
warning [not_gs1] GS1-128 "573313433000000000" starts with FNC1, the GS1 marker, but is not GS1 data (unknown Application Identifier at "5733"). Fine for a carrier's own code; wrong on a GS1 label
FAIL
```

## What it checks

| Code | Severity | Meaning |
|---|---|---|
| `unreadable` | error | An independent decoder (rxing, the Rust port of ZXing) could not read the barcode from the dots a printer would print. |
| `wrong_data` | error | The barcode reads, but as different data than the label asks for. |
| `off_label` | error for a barcode, warning otherwise | Part of the label is drawn past the label edge and will be cut off. Text widths are estimates, so only clear overruns of text are reported. |
| `gs1_invalid` | error | GS1 data with a wrong check digit, length, character set or content (for example a date of month 13). |
| `not_gs1` | warning | A barcode starts with FNC1, the GS1 marker, but its data is not GS1. Normal for some carrier codes, wrong on a GS1 label. |
| `gs1_label` | warning | The GS1 data across the label breaks the pairing rules, e.g. (37) without (00) or (02), or one AI with two values. |
| `quiet_zone` | warning | Lines, graphics or text from other fields inside a barcode's clear space, or the clear space running off the label. |
| `thin_bars` | warning | Narrow bar or module below 0.19 mm (7.5 mil): one dot at 203 dpi, two at 300 dpi. |
| `not_verified` | warning | Drawn but not read back (MaxiCode, for now). |
| `not_previewed` | warning | A command the previewer cannot draw, so that part is not checked. |

Clear space (quiet zone) each side, in modules, from the symbology standards: Code 128, Code 39 and Interleaved 2 of 5: 10 at both ends; EAN-13 and EAN-8: 7 (EAN-13 asks 11 on the left); UPC-A: 9; QR Code: 4 on all sides; PDF417: 2; Data Matrix: 1; Aztec: none.

## Where it runs

The check renders the label with the AnooMark previewer, so it runs anywhere AnooMark does, with no printer and no network. It is deterministic: the same label always gives the same report.

The agent runs it too: the [label review page](template-approvals.md#the-label-check) shows the report under each version, and approving a draft with errors needs an explicit override and a note. AI assistants get it as the `check_label` tool of the [MCP server](mcp.md).

On every pull request, CI runs it on the 10 [real-world labels](../examples/real-world), the 10 [example labels](../examples/labels) and 19 real carrier labels: all pass except one carrier test label with a "TEST LABEL" graphic printed across a barcode, which the check correctly reports as unreadable.

## Limits

- It checks the label as designed. It is not an ISO/IEC 15416/15415 grade of a printed label, which needs a calibrated verifier and the real print.
- Printer fonts are not rasterized, so text is checked by its estimated box, and text drawn over a barcode is reported as a quiet-zone warning rather than a read-back failure.
- MaxiCode is not read back yet.

## Library

The check is the [`anoomark-check`](../crates/anoomark-check) crate (MIT OR Apache-2.0). `check_zpl(zpl, dpi)` or `check(&label)` returns a `Report` that serializes to the same JSON as `--json`.
