# Template format

A template is a JSON file: label size in millimetres, the fields it expects, and the elements to draw. It is printer-neutral; `anoomark compile` turns it into ZPL for any resolution (203, 300, 600 dpi).

```json
{
  "name": "Pallet label",
  "width_mm": 101.6,
  "height_mm": 152.4,
  "fields": [
    { "name": "gtin", "required": true, "numeric": true, "max_length": 14 },
    { "name": "lot", "required": true, "max_length": 20 }
  ],
  "elements": [
    { "type": "text", "x_mm": 5, "y_mm": 5, "height_mm": 6, "content": "LOT {{lot}}" },
    { "type": "barcode", "symbology": "gs1_128", "x_mm": 5, "y_mm": 20, "height_mm": 25,
      "content": "(01){{gtin}}(10){{lot}}" }
  ]
}
```

## Fields

| Key | Meaning |
|---|---|
| `name` | Used in `{{name}}` placeholders |
| `required` | Printing fails when the value is missing or empty |
| `default` | Value used when none is supplied |
| `max_length` | Maximum characters |
| `numeric` | Digits only |

## Elements

Positions are millimetres from the top-left corner of the label.

| `type` | Keys |
|---|---|
| `text` | `x_mm`, `y_mm`, `height_mm`, `content`, optional `rotation`, optional `wrap` (below) |
| `box` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, optional `thickness_mm` (default 0.3). A line is a thin box. |
| `barcode` | `x_mm`, `y_mm`, `symbology`, `content`, optional `height_mm` (1D bar height, default 12), `module_dots` (narrow bar or module size, default 2), `human_readable` (default true), `rotation` |
| `image` | `x_mm`, `y_mm`, `width_mm`, `png_base64` (a PNG, any colour type, at most 4 MiB and 4096 px per side), optional `threshold` (0–255, default 128: darker pixels print black). Height follows the picture's aspect ratio. |

`wrap` makes a text a block of lines, for addresses and descriptions (ZPL `^FB`):

```json
{ "type": "text", "x_mm": 5, "y_mm": 20, "height_mm": 3.5, "content": "{{ship_to}}",
  "wrap": { "width_mm": 60, "max_lines": 4, "align": "left", "line_spacing_mm": 0.5 } }
```

Words move to the next line at `width_mm`; a newline in the data starts a new line. `align` is `left` (default), `center`, `right` or `justify`. Text that needs more than `max_lines` lines is printed over the last line by the printer, so size the block for the longest value (the preview warns).

`rotation` is clockwise degrees: `0`, `90`, `180` or `270`. A rotated element keeps the top-left corner of its rotated bounding box at (`x_mm`, `y_mm`), as ZPL places rotated fields.

### Symbologies

| `symbology` | Standard | Content |
|---|---|---|
| `code128` | ISO/IEC 15417 | Printable ASCII |
| `gs1_128` | GS1 General Specifications | Bracketed GS1 element strings, e.g. `(01){{gtin}}(17){{expiry}}(10){{lot}}`. Check digits and AI formats are verified at compile time, and AI pairing rules across all GS1 barcodes on the label, so a wrong GTIN fails before it reaches a printer. Printed with ZPL `^BC` mode D. |
| `ean13` | ISO/IEC 15420 | 12 digits, or 13 with a check digit that is verified |
| `upc_a` | ISO/IEC 15420 | 11 digits, or 12 with a verified check digit |
| `ean8` | ISO/IEC 15420 | 7 digits, or 8 with a verified check digit |
| `qr` | ISO/IEC 18004 | Any text; error correction level Q |
| `data_matrix` | ISO/IEC 16022 (ECC 200) | Any text |
| `gs1_data_matrix` | GS1 General Specifications | Bracketed GS1 element strings, as for `gs1_128`. Encoded with a leading FNC1 and FNC1 separators after variable-length fields. |
