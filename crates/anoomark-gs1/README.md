# anoomark-gs1

GS1 identifiers, element strings and GS1 Digital Link URIs in Rust: build, parse and validate the data behind GS1 barcodes and the 2D codes of [GS1 Sunrise 2027](https://ref.gs1.org/sme-guidance/2d-retail-systems-playbook/) and digital product passports.

- **All GS1 Application Identifiers**, from the official [GS1 Barcode Syntax Dictionary](https://github.com/gs1/gs1-syntax-dictionary) (shipped unmodified, Apache-2.0): lengths, character sets, pre-defined lengths, Digital Link roles.
- **Validate**: lengths, character sets, GS1 check digits (GTIN, SSCC, GLN, ...), dates, and the dictionary's required and forbidden AI pairings. Checks not implemented yet are reported by `Message::unchecked()`, never silently passed.
- **Element strings**: parse and print `(01)09520123456788(21)12345`, and barcode data with group separators (FNC1) only where needed, pre-defined-length AIs first.
- **GS1 Digital Link**: element string to URI on `id.gs1.org` or your own domain (with qualifiers in standard order and percent-encoding), and URI back to element strings (any domain and path prefix, short GTINs padded to 14 digits, `linkType` and other non-AI parameters ignored).
- No unsafe code, one small dependency (`thiserror`), never panics on malformed input (tested).

```rust
use anoomark_gs1::Message;

let m = Message::parse("(01)09520123456788(17)180426(10)ABC1(21)12345")?;
assert_eq!(
    m.to_digital_link("https://id.gs1.org")?,
    "https://id.gs1.org/01/09520123456788/10/ABC1/21/12345?17=180426"
);
let m = Message::parse_digital_link("https://brand.example.com/01/09520123456788/22/2A")?;
assert_eq!(m.to_bracketed(), "(01)09520123456788(22)2A");
# Ok::<(), anoomark_gs1::Error>(())
```

Conformance tests cover every example in section 5 of the [GS1 Digital Link URI Syntax standard](https://ref.gs1.org/standards/digital-link/uri-syntax/) (release 1.7.0), in both directions.

Status: preview (0.x). Not yet implemented: compressed Digital Link URIs, the remaining dictionary content checks (country and currency codes, `csumalpha`, coordinates and others), GS1 Company Prefix lookups.

## Command line

The `anoomark` CLI wraps this crate:

```
$ anoomark gs1 '(01)09520123456788(17)180426(10)ABC1(21)12345'
valid:          yes
...
barcode data:   01095201234567881718042610ABC1<GS>2112345
digital link:   https://id.gs1.org/01/09520123456788/10/ABC1/21/12345?17=180426
```

## Clean room

Built only from GS1's public standards (GS1 General Specifications, GS1 Digital Link URI Syntax) and GS1's Apache-2.0 Syntax Dictionary. No vendor software was decompiled or inspected. See [docs/clean-room.md](https://github.com/anoo-ai/anoomark/blob/main/docs/clean-room.md).

## Part of AnooMark

This crate is the GS1 layer of [AnooMark](https://github.com/anoo-ai/anoomark), an open-source label control plane for industrial printers. AnooMark itself is AGPL-3.0 with a commercial option. This library is permissively licensed so that any project, open or closed, can use it.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. `data/gs1-syntax-dictionary.txt` is Copyright GS1 AISBL and others, Apache-2.0; see [NOTICE](NOTICE).

Copyright (c) 2026 ANOO Intelligence, LLC. "AnooMark" is a trademark of ANOO Intelligence, LLC; this license does not grant rights to the name.
