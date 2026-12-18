# Carrier labels from a public source

These 19 files are shipping labels as carrier systems send them to Zebra
printers. They come unmodified (line endings stored as LF) from the `testdata` folder of
[zebrash](https://github.com/ingridhq/zebrash), a ZPL renderer published by
Ingrid (a delivery-experience company that prints labels for many carriers),
at commit `c6ffa358ceb6415db7294ee745b434cc5b353186`. zebrash is under the
MIT license, kept here as [LICENSE-zebrash](LICENSE-zebrash). The shipments
are test or anonymised data (addresses such as `logistics@ingrid.com`).

| File (as named upstream) | Carrier | Barcodes |
|---|---|---|
| `amazon.zpl` | Amazon Shipping | Code 39, Code 128 |
| `bstc.zpl` | BSTC | none (text and logo) |
| `dbs.zpl` | DB Schenker | 2 × Code 128 (mode D data that is not GS1), logo |
| `dhlpaket.zpl` | DHL Paket | 2 × GS1-128, logo |
| `dhlparceluk.zpl` | DHL Parcel UK | none (text and boxes) |
| `dpdpl.zpl` | DPD Poland | none (text and logo) |
| `fedex.zpl` | FedEx | PDF417, Code 128 |
| `glscz.zpl` | GLS Czech Republic | Interleaved 2 of 5 with data the symbology cannot encode (printers draw nothing there), logo |
| `glsdk_return.zpl` | GLS Denmark (return) | Interleaved 2 of 5, 2 × Data Matrix |
| `icapaket.zpl` | ICA Paket | Code 128, logos |
| `pnldpd.zpl` | DPD via PostNL | Aztec, Code 128, logos |
| `pocztex.zpl` | Pocztex | Code 128, Data Matrix 18 × 18 |
| `porterbuddy.zpl` | Porterbuddy | Code 128, 2 × QR (level L) |
| `posten.zpl` | Posten | Code 39, logos |
| `return_qrcode.zpl` | return label | QR |
| `swisspost.zpl` | Swiss Post | Code 128, logos |
| `ups.zpl` | UPS | MaxiCode, 2 × Code 128 |
| `ups_surepost.zpl` | UPS SurePost | MaxiCode, 3 × Code 128, Data Matrix |
| `usps.zpl` | USPS | GS1-128 (IMpb), 2 × Data Matrix |

Left out on purpose: the zebrash files that are Zebra's or Labelary's own
sample labels (we do not copy vendor material into the repository), one file
whose line breaks were mangled into literal `\r\n` text, and labels from other
projects that were written by hand rather than produced by a carrier system.

Used by `tests/carrier_labels.rs` (every barcode decoded by an independent
reader, rxing) and `crates/anoomark-core/tests/carrier_import.rs` (each label
imported into a template, compiled back and compared dot for dot).
