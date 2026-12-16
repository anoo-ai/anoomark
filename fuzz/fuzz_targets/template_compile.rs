// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC
//! Templates and print data arrive over the agent's HTTP API. Loading and
//! compiling arbitrary JSON must return errors, never panic.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    let (tpl, values) = data.split_once('\u{0}').unwrap_or((data, "{}"));
    let Ok(t) = anoomark_core::Template::from_json(tpl) else {
        return;
    };
    let Ok(d) = serde_json::from_str::<anoomark_core::Data>(values) else {
        return;
    };
    for dpi in [203, 300, 600] {
        let _ = t.compile_zpl(&d, dpi);
    }
});
