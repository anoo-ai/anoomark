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
