// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
//! ZPL from outside systems is untrusted: parsing, rendering and SVG output
//! must never panic, hang or blow up memory.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(zpl) = std::str::from_utf8(data) else {
        return;
    };
    let _ = anoomark_zpl::parse(zpl);
    for dpi in [203, 300] {
        let label = anoomark_zpl::render(zpl, dpi);
        let _ = label.to_svg();
    }
});
