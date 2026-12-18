# anoomark-check

Preflight checks for printer labels, before they print. Part of [AnooMark](https://github.com/anoo-ai/anoomark).

Give it ZPL (or a label rendered by [`anoomark-zpl`](../anoomark-zpl)) and it:

- **reads back every barcode** from a printer-resolution image with an independent decoder ([rxing](https://github.com/rxing-core/rxing), the Rust port of ZXing) and compares the result with the data the label asks for;
- checks each barcode's **quiet zone** for lines, graphics and text from other fields, and for running off the label;
- flags anything **cut off at the label edge**;
- flags **bars or modules thinner than 0.19 mm**, which print unevenly on thermal printers;
- validates **GS1 data** (application identifiers, check digits, formats) in each symbol and the GS1 pairing rules across the label;
- lists anything the previewer could not draw, so nothing goes unchecked silently.

Every finding has a severity (`error` or `warning`), a stable `code` and a plain-language message, and the whole report serializes to JSON, so programs and AI agents can act on it.

```rust
let zpl = "^XA^PW406^LL203^FO60,40^BY2^BCN,80,Y,N,N^FDAB-12345^FS^XZ";
let report = anoomark_check::check_zpl(zpl, 203);
assert!(report.passed());
println!("{}", report.to_text());
```

Command line: `anoomark check label.zpl` (or a template with `--data`), `--json` for the report as JSON. See [docs/check.md](../../docs/check.md).

This checks what a label *should* look like when printed. It is not an ISO/IEC 15416/15415 print-quality grade of a printed label, which needs a calibrated verifier.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
