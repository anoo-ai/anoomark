# Clean-room development policy

AnooMark interoperates with printers and enterprise systems made by other companies. We build that interoperability only from material that is public and lawfully obtained. This keeps the project, its contributors, and its users safe, and it is a condition of the [CLA](../CLA.md).

## Allowed sources

- Published programming guides and manuals for printer command languages (for example, the ZPL II Programming Guide that the vendor makes publicly available).
- International and industry standards: ISO/IEC 15417 (Code 128), ISO/IEC 18004 (QR Code), ISO/IEC 16022 (Data Matrix), GS1 General Specifications and GS1 Digital Link, and similar.
- Public API documentation for ERP and WMS systems, used under their published terms.
- Black-box observation of devices you own or are authorized to use, for example sending commands to a printer or emulator and observing the printed output or status responses.
- Permissively licensed open-source code, used as a test oracle or dependency under its license and recorded in `deny.toml`/`Cargo.lock`.

## Not allowed

- Decompiling, disassembling, debugging, or otherwise inspecting the internals of proprietary label design or print management software, drivers, or firmware.
- Using material obtained under an NDA, a partner agreement that restricts use, or in breach of a license agreement or terms of service.
- Copying text, tables, sample files, fonts, or images from vendor documentation into the repository. Describe behaviour in your own words and cite the public source.
- Copying file formats of proprietary template files by examining those files, unless the format is publicly documented.

## Documenting provenance

When you implement behaviour from a specification, cite the source in the code or pull request (document name, version, section). When you implement behaviour from observed device output, say which device and firmware you tested. Reviewers may ask for this before merging.

## If you are unsure

Ask in the pull request or email geeta@anoo.ai before writing the code. It is much easier to plan a clean implementation than to remove a tainted one.

## Verification used so far

- The Code 128 encoder was written from the public symbology definition and its output was compared bar-for-bar with an independent MIT-licensed implementation (`python-barcode`) for a set of test strings. That library was used only as a test oracle and is not part of AnooMark.
- QR encoding uses the MIT/Apache-licensed `qrcode` crate.
- Code 39 and Interleaved 2 of 5 were written from ISO/IEC 16388 and ISO/IEC 16390 (GS1 General Specifications §5.3 for ITF-14). The PDF417 encoder (compaction, Reed-Solomon over GF(929), row indicators) was written from ISO/IEC 15438, with the codeword bar-pattern tables taken from Apache-2.0 ZXing/rxing. The MaxiCode encoder was written from the public ZPL II Programming Guide (`^BD` field data) and ISO/IEC 16023, with the module placement table and primary-message bit layout taken from the Apache-2.0 ZXing/rxing decoder. Both are attributed in NOTICE. The Aztec encoder (`^BO`) was written from ISO/IEC 24778 and the ZPL II Programming Guide, following the structure of the Apache-2.0 ZXing Aztec encoder (high-level modes, Reed-Solomon fields, layout); it is attributed in NOTICE too. The 19 carrier test labels in `crates/anoomark-zpl/tests/fixtures/carriers/` are output of carrier systems published by the MIT-licensed zebrash project, not vendor sample files; their source and license are recorded next to them.
- Every symbology the previewer draws is rasterised and decoded with rxing (Apache-2.0, a dev-dependency) in `crates/anoomark-zpl/tests/symbologies.rs` and `tests/real_world.rs`.
