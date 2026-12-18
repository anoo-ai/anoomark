# Real-world ZPL

[`examples/labels`](../labels) shows labels that AnooMark itself designs and compiles. This folder is the other direction: ZPL **as other systems write it**, the files a site already has when it switches to AnooMark. They use the habits found in the field: a setup-only format before the label, prefix changes (`~CC`, `~CT`), bitmap fonts, `^FT` baselines, field reverse, stored formats recalled with `^XF`, graphics downloaded with `~DG`, and carrier symbologies.

A test ([`crates/anoomark-zpl/tests/real_world.rs`](../../crates/anoomark-zpl/tests/real_world.rs)) previews every file, requires **zero warnings**, rasterises the label and **reads every barcode back with an independent decoder** (rxing, the Rust port of ZXing), comparing the decoded data with what the label should carry.

| File | Format | What it exercises | Public source of the layout |
|---|---|---|---|
| `d365-license-plate.zpl` | 2×1 in | Setup-only format first, `~TA`/`~JS`/`^JUS`, bitmap font A, `^FH`, `^FT` Code 128 | Microsoft Learn, *Document routing label layouts* (Dynamics 365 SCM) |
| `d365-wave-carton-sscc.zpl` | 4×6 in | `CT~~CD,~CC^~CT~` preamble, GS1-128 with `>;>8` invocation codes, SSCC, `^FB` centring, ruled sections | Microsoft Learn, *Configure wave label printing* (carton label scenario) |
| `d365-container.zpl` | 4×6 in | `^LH` label home, font T with spaces between commands (`^FO0,0 ^AT ^FD…`), expanded row lines, Code 39 | Microsoft Learn, *Configure wave label printing* (container label scenario) |
| `gs1-logistic-pallet.zpl` | 4×6 in | GS1 logistic label: `(02)(37)(15)(10)` and SSCC `(00)` in Code 128 mode D, `^CF` default font | GS1 Logistic Label Guideline; GS1 General Specifications §2.2, §5.4 |
| `itf14-case.zpl` | 4×2 in | ITF-14 (`^B2`) inside a bearer-bar frame | GS1 General Specifications §5.3 (ITF-14) |
| `gs1-datamatrix-pharma.zpl` | 2×1.25 in | GS1 Data Matrix with `_1` FNC1 escapes (`^BX…,_`), data split across lines, `^FB` | GS1 General Specifications §5.6; GS1 US DSCSA guideline (product identifier) |
| `parcel-maxicode-pdf417.zpl` | 4×6 in | MaxiCode mode 2 with a structured carrier message (`^BD`, `^FH` for RS/GS/EOT), PDF417 (`^B7`), reversed text (`^FR`) on a rounded box, circle (`^GC`) | ISO/IEC 16023 (MaxiCode), ISO/IEC 15438 (PDF417), ANSI MH10.8.3 (format 01/96); ZPL II Programming Guide `^BD`. Generic carrier, not a real carrier's label. |
| `aiag-b10-container.zpl` | 4×6 in | Code 39 (`^B3`) with ANSI MH10.8.2 data identifiers (P, Q, V, S), bitmap fonts B, D, E | AIAG B-10 trading-partner label (public summaries); ANSI MH10.8.2 |
| `ghs-drum-rotated.zpl` | 6×4 in | GHS pictogram diamonds from `^GD` diagonals, `^GC`/`^GE`, `~DG` + `^XG` logo at 2×, `^FWR` and `^A0B` rotated text, `^FR` signal word, QR to an SDS | UN GHS rev. 10 label elements; ZPL II Programming Guide |
| `stored-format-recall.zpl` | 2×1 in | `^DF` stored format with `^FN` prompts, `:Z64:` compressed `^GF` logo, `^SN` serial, rounded `^GB`, then `^XF` recall that fills the fields | ZPL II Programming Guide (`^DF`, `^XF`, `^FN`, `^SN`) |

Clean room: every file was written for this repository. Structures follow the public documents named above, in our own words and values; nothing was copied from vendor sample files. Company names (Northwind, Contoso) are fictitious, GTINs and SSCCs use GS1's published example company prefix 0614141 with correct check digits, and tracking numbers are made up.

Preview any of them without a printer:

```bash
anoomark preview examples/real-world/parcel-maxicode-pdf417.zpl -o parcel.svg
```
