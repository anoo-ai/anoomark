# Real-world label set

Ten label formats that warehouses, factories and shops actually print, built as AnooMark templates. Each has a template (`.json`), sample data (`.data.json`), the compiled ZPL for a 203 dpi printer (`.zpl`) and a true-to-size preview (`.svg`). A test (`crates/anoomark-core/tests/label_set.rs`) compiles every one at 203, 300 and 600 dpi, checks the preview draws it without warnings, and compares the ZPL with the checked-in file. Regenerate with `scripts/labels.sh`.

| Label | Size | What it shows |
|---|---|---|
| `gs1-pallet-sscc` | 4×6 in | GS1 logistic label: SSCC `(00)`, content `(02)`+`(37)`, batch and best-before, two GS1-128 barcodes. GS1 pairing rules are checked across both barcodes. |
| `gs1-carton` | 4×3 in | Case label: GS1-128 with `(01)(17)(10)` |
| `udi-medical-device` | 2×1 in | Medical device UDI: GS1 Data Matrix `(01)(17)(10)(21)` with human-readable lines |
| `pharma-dscsa-unit` | 2×1 in | Pharmaceutical product identifier: GS1 Data Matrix `(01)(21)(17)(10)` |
| `battery-passport` | 2×2 in | GS1 Digital Link QR, as used for the EU battery passport |
| `ghs-chemical` | 4×4 in | Chemical label with a hazard pictogram (a PNG image) and signal word |
| `warehouse-location` | 4×1 in | Bin location: Code 128 and a rotated zone name |
| `retail-shelf` | 2×1.25 in | Shelf label with an EAN-13 barcode |
| `asset-tag` | 2×1 in | Logo, Code 128 and QR |
| `shipping-4x6` | 4×6 in | Generic shipping label with Code 128 and Data Matrix (not a carrier format) |

The layouts follow public guidance (for example the GS1 Logistic Label Guideline and the GS1 General Specifications) but are demonstrations, not certified compliant labels; regulated labels still need the site's own validation. Numbers such as GTINs and SSCCs are GS1's published example numbers or made up, with valid check digits. The pictogram and logo are drawn from scratch.
