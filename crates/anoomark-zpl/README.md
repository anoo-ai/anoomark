# anoomark-zpl

Parse, lint and preview ZPL II label code in Rust, with no printer and no vendor software.

- **Parse** ZPL into commands, including `^CC`/`~CC` and `^CT`/`~CT` prefix changes.
- **Render** a label to shapes in printer dots (203, 300 or 600 dpi) and to a true-to-scale **SVG** preview: text, boxes, Code 128 and QR codes.
- **Lint**: every command the renderer does not support, or only approximates, comes back as a warning instead of being silently dropped.
- **Code 128** encoder (ISO/IEC 15417) with automatic B/C subset switching.
- Pure Rust, no unsafe code, builds for WebAssembly. Robust on untrusted input: random and malformed ZPL never panics (tested).

```rust
let zpl = "^XA^FO20,20^GB200,100,4^FS^FO40,50^A0N,30,30^FDHello^FS^XZ";
let label = anoomark_zpl::render(zpl, 203);
for w in &label.warnings {
    eprintln!("{w:?}");
}
std::fs::write("label.svg", label.to_svg()).unwrap();
```

Status: early (0.x). Command coverage is growing; unsupported commands are reported, never guessed.

## Clean room

Built only from Zebra's publicly available ZPL II Programming Guide and the ISO/IEC symbology standards. No vendor software was decompiled or inspected. See [docs/clean-room.md](https://github.com/anoo-ai/anoomark/blob/main/docs/clean-room.md).

## Part of AnooMark

This crate is the label preview engine of [AnooMark](https://github.com/anoo-ai/anoomark), an open-source label control plane for industrial printers. AnooMark itself is AGPL-3.0 with a commercial option. This library is permissively licensed so that any project, open or closed, can use it.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Copyright (c) 2026 ANOO Intelligence, LLC. "AnooMark" is a trademark of ANOO Intelligence, LLC; this license does not grant rights to the name.
