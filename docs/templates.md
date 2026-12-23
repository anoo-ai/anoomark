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
| `name` | Used in `{{name}}` placeholders. `{{name:1 2 5 5 1}}` prints the value in groups of those sizes separated by spaces (`10614141000019` as `1 06 14141 00001 9`, the way a GTIN is written under ITF-14); the sizes must add up to the value's length or the label fails to compile. |
| `required` | Printing fails when the value is missing or empty |
| `default` | Value used when none is supplied |
| `max_length` | Maximum characters |
| `numeric` | Digits only |
| `date` | The value is a date: print it as `yymmdd` (GS1 AIs 11 to 17), `yyyymmdd` or `iso` (`YYYY-MM-DD`), whatever form it arrives in. Accepted: `YYYY-MM-DD` (a time after it is ignored), `YYYYMMDD`, `YYMMDD`, and with `date_order`, dates with the year last. Two-digit years are 2000 to 2099. An impossible date (`2027-02-30`) is refused. |
| `date_order` | `mdy` (`4/24/2027`, as Dynamics 365 sends dates for a US user) or `dmy` (`24/4/2027`, `24.04.2027`). Without it, a date with the year last is refused, since `4/5/2027` could be April or May. |

## Elements

Positions are millimetres from the top-left corner of the label.

| `type` | Keys |
|---|---|
| `text` | `x_mm`, `y_mm`, `height_mm`, `content`, optional `font_width_mm` (character width for condensed or wide text, default: same as the height), optional `rotation`, optional `wrap` (below), optional `reverse` (white where it crosses black, for text on a filled box), optional `font` (a built-in printer font: bitmap `A` to `H` or `P` to `V`; default: the scalable font 0), optional `baseline` (true: (x, y) is where the text baseline starts, as ZPL `^FT` places it, and rotated text turns about that point; default: the top-left corner of the rotated box) |
| `box` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, optional `thickness_mm` (default 0.3), `rounding` (0 square to 8, default 0), `white` (draw in white, default false), `reverse` (invert what is under it, default false). A straight line is a thin box. |
| `ellipse` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, optional `thickness_mm` (default 0.3). Equal width and height make a circle; a thickness reaching the centre fills it. |
| `line` | `x_mm`, `y_mm`, `width_mm`, `height_mm`, `direction` (`down`: top-left to bottom-right, `up`: bottom-left to top-right, `horizontal`: along the top of the box, `vertical`: down its left side), optional `thickness_mm`, optional `white`. A diagonal, for example the sides of a hazard diamond, or a straight rule. `direction` may be left out when the line is no taller (or no wider) than its thickness: it is then horizontal (or vertical). A horizontal line needs only `width_mm` (its length), a vertical one only `height_mm`; a diagonal needs both. |
| `barcode` | `x_mm`, `y_mm`, `symbology`, `content`, optional `height_mm` (1D bar height, default 12), `module_dots` (narrow bar or module size, default 2), `human_readable` (default true), `rotation`, `reverse` (invert what is under it, for barcodes on a filled box), and the per-symbology options below |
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
| `code128` | ISO/IEC 15417 | Printable ASCII. A group separator (U+001D) is printed as FNC1, for carrier codes that use FNC1 outside GS1. |
| `gs1_128` | GS1 General Specifications | Bracketed GS1 element strings, e.g. `(01){{gtin}}(17){{expiry}}(10){{lot}}`. Check digits and AI formats are verified at compile time, and AI pairing rules across all GS1 barcodes on the label, so a wrong GTIN fails before it reaches a printer. Printed with ZPL `^BC` mode D. |
| `ean13` | ISO/IEC 15420 | 12 digits, or 13 with a check digit that is verified |
| `upc_a` | ISO/IEC 15420 | 11 digits, or 12 with a verified check digit |
| `ean8` | ISO/IEC 15420 | 7 digits, or 8 with a verified check digit |
| `qr` | ISO/IEC 18004 | Any text; error correction level Q unless `error_correction` says otherwise |
| `data_matrix` | ISO/IEC 16022 (ECC 200) | Any text |
| `gs1_data_matrix` | GS1 General Specifications | Bracketed GS1 element strings, as for `gs1_128`. Encoded with a leading FNC1 and FNC1 separators after variable-length fields. |
| `code39` | ISO/IEC 16388 | Upper-case letters, digits and `-. $/+%`. Automotive (AIAG B-10) and older systems. |
| `itf` | ISO/IEC 16390 | Digits; an odd count gets a leading 0. 14 digits is ITF-14, the GS1 carton code. |
| `pdf417` | ISO/IEC 15438 | Any text |
| `aztec` | ISO/IEC 24778 | Any text. Used on European parcel labels. |
| `maxicode` | ISO/IEC 16023 | The ZPL `^BD` field. Modes 2 and 3 (carrier parcels): class of service (3 digits), country (3 digits) and postal code (9 digits in mode 2, 6 characters in mode 3), then the message. |

Options for the newer symbologies, all optional:

| Key | Applies to | Meaning |
|---|---|---|
| `check_digit` | `code39`, `itf` | Add a check character (mod 43, or mod 10 for `itf`). Default false. |
| `ratio` | `code39`, `itf` | Wide-to-narrow bar ratio, 2.0 to 3.0. Default 3.0. |
| `bearer_mm` | `itf` | A bearer bar frame this thick around the bars and their quiet zones (10 narrow bars each side), touching the top and bottom of the bars, as GS1 asks for ITF-14 on cartons (at least twice the narrow bar). `x_mm`, `y_mm` stay the top-left of the bars, so leave room for the frame. Needs `"human_readable": false`: print the digits as a text below the frame, grouped as `{{gtin:1 2 5 5 1}}`. |
| `bearer_quiet_mm` | `itf` with `bearer_mm` | The white between the bars and the frame's sides, in mm. Default and minimum: 10 narrow bars (the GS1 quiet zone). |
| `columns` | `pdf417` | Data columns, 1 to 30. Default: chosen for a symbol about twice as wide as tall. |
| `columns`, `rows` | `data_matrix`, `gs1_data_matrix` | A fixed symbol size, e.g. 18 × 18 (both 8 to 144, set together). Default: the smallest square that holds the data. |
| `error_correction` | `qr` | `L`, `M`, `Q` or `H`. Default `Q`. |
| `aztec_size` | `aztec` | 1 to 99: error correction percent; 101 to 104: compact symbol with that many layers (minus 100); 201 to 232: full symbol with that many layers (minus 200). Default: 23 % error correction, smallest symbol. |
| `security_level` | `pdf417` | Error correction level 0 to 8. Default: the level ISO/IEC 15438 recommends for the data size. |
| `row_height` | `pdf417` | Row height in modules. Default 3, the standard's minimum. |
| `mode` | `maxicode` | 2 (US postal code), 3 (international postal code), 4 (standard) or 6 (reader programming). Default 2. |
