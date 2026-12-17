# Importing existing labels

A site that already prints labels has hundreds of them, designed in BarTender, NiceLabel, Loftware, Dynamics 365 or by hand. AnooMark does not open those design files (that would mean reverse-engineering proprietary formats, which our [clean-room policy](clean-room.md) rules out). Instead it reads what every one of those systems already produces: the ZPL it sends to the printer.

## 1. Capture the ZPL

Any of these works:

- **Print to file.** Most label tools and Windows ZPL printer drivers can print to a file instead of a port. Print each label once with typical data.
- **Capture with the emulator.** Run `anoomark emulate --listen 0.0.0.0:9100 --out captured` on a PC, and point a test printer queue in the existing system at that PC's address, port 9100. Every label sent is saved as `captured/label-00001.zpl` (and a preview `.svg`). Nothing else in the existing setup changes.
- **Stored formats.** If the site downloads formats to its printers (`^DF` with `^FN` fields, recalled with `^XF`), capture the download; its variable fields become template fields.

## 2. Import

```bash
anoomark import captured/label-00001.zpl --dpi 203 --name pallet -o pallet.json
```

`--dpi` is the resolution the ZPL was written for (203, 300 or 600). The result is an ordinary [template](templates.md):

- Text, boxes and lines, Code 128, GS1-128 (mode D or `>8` FNC1), QR, Data Matrix and GS1 Data Matrix, rotated fields and inline logos (`^GF`, kept as a PNG) are imported.
- `^FN` fields in stored formats become `{{placeholders}}` with field definitions; `^FN1"Ship To"` becomes a field named `ship_to`.
- Dynamics 365 label layouts mark fields as `$FieldName# Importing existing labels

A site that already prints labels has hundreds of them, designed in BarTender, NiceLabel, Loftware, Dynamics 365 or by hand. AnooMark does not open those design files (that would mean reverse-engineering proprietary formats, which our [clean-room policy](clean-room.md) rules out). Instead it reads what every one of those systems already produces: the ZPL it sends to the printer.

## 1. Capture the ZPL

Any of these works:

- **Print to file.** Most label tools and Windows ZPL printer drivers can print to a file instead of a port. Print each label once with typical data.
- **Capture with the emulator.** Run `anoomark emulate --listen 0.0.0.0:9100 --out captured` on a PC, and point a test printer queue in the existing system at that PC's address, port 9100. Every label sent is saved as `captured/label-00001.zpl` (and a preview `.svg`). Nothing else in the existing setup changes.
- **Stored formats.** If the site downloads formats to its printers (`^DF` with `^FN` fields, recalled with `^XF`), capture the download; its variable fields become template fields.

## 2. Import

```bash
anoomark import captured/label-00001.zpl --dpi 203 --name pallet -o pallet.json
```

`--dpi` is the resolution the ZPL was written for (203, 300 or 600). The result is an ordinary [template](templates.md):

- Text, boxes and lines, Code 128, GS1-128 (mode D or `>8` FNC1), QR, Data Matrix and GS1 Data Matrix, rotated fields and inline logos (`^GF`, kept as a PNG) are imported.
- `^FN` fields in stored formats become `{{placeholders}}` with field definitions; `^FN1"Ship To"` becomes a field named `ship_to`.
; each becomes a `{{FieldName}}` placeholder with the same name, so the field values D365 sends bind to the template unchanged.
- Other data in printed labels stays literal. Replace the values that change (serial, lot, address) with `{{placeholders}}` and add them to `fields`.
- Anything not imported (other fonts, stored graphics `^XG`, printer settings such as `^LS`) is listed as a warning with its byte offset, so nothing is dropped silently.

## 3. Check

```bash
anoomark compile pallet.json -o check.zpl
anoomark preview check.zpl -o check.svg
```

Compare `check.svg` with the preview of the captured label (`anoomark preview captured/label-00001.zpl`). Layout positions round-trip to the printer dot.
