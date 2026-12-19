# anoomark-uii

MIL-STD-130 Unique Item Identifiers (UII) in Rust: build the UII that the US Department of Defense uses to identify a marked item, write the ISO/IEC 15434 message that goes into its Data Matrix mark, and read a scanned mark back to its UII.

- **Build** construct 1 (enterprise + serial) and construct 2 (enterprise + original part, lot or batch number + serial) UIIs from a CAGE/NCAGE code (`D`), DUNS number (`UN`) or DoDAAC (`LD`). Checked for the MIL-STD-130 character set (A-Z, 0-9, `-`, `/`) and the 50-character limit.
- **Write** the mark's message with ANSI MH10.8.2 Data Identifiers (format 06: `17V`, `12V`, `18V`, `1P`, `S`, `25S`), ATA text element identifiers (format 12: `MFR`, `DUN`, `PNO`, `SER`, `UID`), or a GS1 GIAI (format 05: AI `8004`), and a ZPL `^BX` Data Matrix field to print it.
- **Read** a scanned mark (formats 05, 06, 12 and the older DD) back to its UII. Marks with two enterprise identifiers, or a qualifier that appears twice with different values, are refused, never guessed. Elements that are not part of the UII are listed by `Mark::unused()`.
- No unsafe code, never panics on malformed input (tested and fuzzed). Depends only on `thiserror` and [`anoomark-gs1`](../anoomark-gs1) (for GIAI checks).

```rust
use anoomark_uii::{visible, Enterprise, Format, Mark, Uii};

let uii = Uii::construct2(Enterprise::cage("1HLD9")?, "ABCDE", "000001")?;
assert_eq!(uii.as_str(), "D1HLD9ABCDE000001");
assert_eq!(
    visible(&uii.to_message(Format::DataIdentifiers)),
    "[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>"
);

let mark = Mark::parse("[)><RS>12<GS>MFR 1HLD9<GS>PNO ABCDE<GS>SEQ 000001<RS><EOT>")?;
assert_eq!(mark.uii()?, uii);
# Ok::<(), anoomark_uii::Error>(())
```

Construct 1 UIIs, DoDAAC construct 2 UIIs in format 12, and UIIs read as a single value are written as one element that carries the whole UII (`25S` in format 06, `UID` in format 12), so a reader never has to guess the construct.

Status: preview (0.x). Not yet implemented: other issuing agencies (EHIBCC, Telcordia and others), GS1 GRAI and VIN/ESN equivalents, text elements `USN`, `UST`, `SPL`, MIL-STD-130 data plate layout, and IUID Registry submission. Check the result against MIL-STD-130 and your contract's DFARS 252.211-7003 requirements before marking parts.

## Command line

```
$ anoomark uii '[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>'
  17V   1HLD9
  1P    ABCDE
  S     000001
uii:            D1HLD9ABCDE000001
construct:      2
format 06:      [)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>
format 12:      [)><RS>12<GS>MFR 1HLD9<GS>PNO ABCDE<GS>SER 000001<RS><EOT>
zpl:            ^BXN,8,200,,,,_^FD[)>_d03006_d02917V1HLD9_d0291PABCDE_d029S000001_d030_d004^FS

$ anoomark uii --cage 1HLD9 --part ABCDE --serial 000001
```

## Clean room

Built only from public documents: MIL-STD-130N (the DoD standard practice for identification marking, publicly released) and public DoD IUID guidance, the ISO/IEC 15434 message structure as described there, and the GS1 General Specifications for the GIAI. No vendor marking or verification software was inspected. See [docs/clean-room.md](../../docs/clean-room.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Copyright (c) 2026 ANOO Intelligence, LLC.
