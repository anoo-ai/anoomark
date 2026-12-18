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
| `text` | `x_mm`, `y_mm`, `height_mm`, `content`, optional `rotation`, optional `wrap` (below), optional `reverse` (white where it crosses black, for text on a filled box) |
| `box` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, optional `thickness_mm` (default 0.3), `rounding` (0 square to 8, default 0), `white` (draw in white, default false). A straight line is a thin box. |
| `ellipse` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, optional `thickness_mm` (default 0.3). Equal width and height make a circle; a thickness reaching the centre fills it. |
| `line` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, `direction` (`down`: top-left to bottom-right, `up`: bottom-left to top-right), optional `thickness_mm`. A diagonal, for example the sides of a hazard diamond. |
| `barcode` | `x_mm`, `y_mm`, `symbology`, `content`, optional `height_mm` (1D bar height, default 12), `module_dots` (narrow bar or module size, default 2), `human_readable` (default true), `rotation`, and the per-symbology options below |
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
| `code39` | ISO/IEC 16388 | Upper-case letters, digits and `-. $/+%`. Automotive (AIAG B-10) and older systems. |
| `itf` | ISO/IEC 16390 | Digits; an odd count gets a leading 0. 14 digits is ITF-14, the GS1 carton code. |
| `pdf417` | ISO/IEC 15438 | Any text |
| `maxicode` | ISO/IEC 16023 | The ZPL `^BD` field. Modes 2 and 3 (carrier parcels): class of service (3 digits), country (3 digits) and postal code (9 digits in mode 2, 6 characters in mode 3), then the message. |

Options for the newer symbologies, all optional:

| Key | Applies to | Meaning |
|---|---|---|
| `check_digit` | `code39`, `itf` | Add a check character (mod 43, or mod 10 for `itf`). Default false. |
| `ratio` | `code39`, `itf` | Wide-to-narrow bar ratio, 2.0 to 3.0. Default 3.0. |
| `columns` | `pdf417` | Data columns, 1 to 30. Default: chosen for a symbol about twice as wide as tall. |
| `security_level` | `pdf417` | Error correction level 0 to 8. Default: the level ISO/IEC 15438 recommends for the data size. |
| `row_height` | `pdf417` | Row height in modules. Default 3, the standard's minimum. |
| `mode` | `maxicode` | 2 (US postal code), 3 (international postal code), 4 (standard) or 6 (reader programming). Default 2. |
