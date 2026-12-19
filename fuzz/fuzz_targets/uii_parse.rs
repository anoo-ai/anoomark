// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
//! MIL-STD-130 marks come from scanners. Parsing must never panic, and any
//! UII read from a mark must survive being marked and read again.
#![no_main]
use anoomark_uii::{Format, Mark};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    for input in [
        data.to_string(),
        format!("[)>\u{1e}06\u{1d}{data}"),
        format!("[)>\u{1e}12\u{1d}{data}"),
    ] {
        let Ok(mark) = Mark::parse(&input) else {
            continue;
        };
        let Ok(uii) = mark.uii() else {
            continue;
        };
        for f in [Format::Gs1, Format::DataIdentifiers, Format::TextElements] {
            let again = Mark::parse(&uii.to_message(f))
                .and_then(|m| m.uii())
                .expect("own mark reads back");
            assert_eq!(again.as_str(), uii.as_str());
        }
        let _ = uii.to_zpl(Format::DataIdentifiers, 8);
    }
});
