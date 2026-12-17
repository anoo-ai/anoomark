// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC
//! Imported ZPL comes from other systems and is untrusted: importing must
//! never panic, and an imported template must compile without panicking.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(zpl) = std::str::from_utf8(data) else {
        return;
    };
    let imp = anoomark_core::import_zpl(zpl, 203, "fuzz");
    let _ = imp.template.compile_zpl(&anoomark_core::Data::new(), 203);
});
