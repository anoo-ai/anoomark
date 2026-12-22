# Importing existing labels

A site that already prints labels has hundreds of them, designed in BarTender, NiceLabel, Loftware, Dynamics 365 or by hand. AnooMark does not open those design files (that would mean reverse-engineering proprietary formats, which our [clean-room policy](clean-room.md) rules out). Instead it reads what every one of those systems already produces: the ZPL it sends to the printer.

`-o` does not replace an existing file, because you may have edited it
since. With `--force` it does, and keeps the old one as `<file>.bak`.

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

- Text (including reversed `^FR` text), boxes (rounded and white too), circles and ellipses (`^GC`, `^GE`), diagonal lines (`^GD`), Code 128, GS1-128 (mode D or `>8` FNC1), Code 39, Interleaved 2 of 5 and ITF-14, PDF417, MaxiCode, Aztec, QR (with its error correction level), Data Matrix (with a fixed size such as 18 × 18) and GS1 Data Matrix, rotated fields, right-justified fields, condensed fonts, reverse labels (`^LRY`) and logos are imported. Logos can be inline (`^GF`) or downloaded first and recalled (`~DG` with `^XG` or `^IM`); either way they are kept as a PNG.
- Printer fonts A to H and P to V are kept (template key `font`), so text prints with the same font and length. Rotated text placed with `^FT` keeps its baseline anchor (`baseline`). Text positions stay within one printer dot.
- Files holding several formats (a setup format first, then the label) are read as a printer would: settings such as label width and home position carry over, and the label that draws is imported.
- `^FN` fields in stored formats become `{{placeholders}}` with field definitions; `^FN1"Ship To"` becomes a field named `ship_to`. A file that downloads a format (`^DF`) and then recalls it (`^XF`) with data imports the format, and the recalled values become the fields' defaults.
- Dynamics 365 label layouts mark fields as `$FieldName$`; each becomes a `{{FieldName}}` placeholder with the same name, so the field values D365 sends bind to the template unchanged.
- Other data in printed labels stays literal. Replace the values that change (serial, lot, address) with `{{placeholders}}` and add them to `fields`.
- Text blocks (`^FB`) become text with `wrap`, keeping width, lines, spacing and alignment; `&` line breaks become newlines.
- Carrier barcodes that use FNC1 but are not GS1 data stay Code 128 with their FNC1 characters. When the GS1 barcodes on a label do not form one valid GS1 message, as on many carrier labels, the GS1-128 ones are kept as Code 128 the same way (one warning). Barcode data the symbology cannot encode, which the printer leaves blank, is left out with a warning.
- Anything not imported (printer-side serial numbers `^SN`, graphics that were never downloaded) is listed as a warning with its byte offset, so nothing is dropped silently. Printer settings that do not change the printed image (speed, darkness, media type) are ignored.

The ten files in [`examples/real-world/`](../examples/real-world/) (Dynamics 365 warehouse labels, GS1 pallet and case labels, a pharma Data Matrix, a parcel label with MaxiCode and PDF417, an AIAG B-10 container label, a rotated GHS drum label and a stored-format file) are imported in the test suite, compiled back and compared with the original pixel by pixel: all ten match exactly. So do 19 real carrier labels (UPS, UPS SurePost, FedEx, USPS, DHL Paket, DHL Parcel UK, DPD, GLS, Amazon Shipping, Swiss Post, Posten, Pocztex and others) published by the MIT-licensed [zebrash](https://github.com/ingridhq/zebrash) project; see [their sources](../crates/anoomark-zpl/tests/fixtures/carriers/README.md).

## 3. Check

```bash
anoomark compile pallet.json -o check.zpl
anoomark preview check.zpl -o check.svg
```

Compare `check.svg` with the preview of the captured label (`anoomark preview captured/label-00001.zpl`). Layout positions round-trip to the printer dot.
