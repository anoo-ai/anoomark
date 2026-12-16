// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
//! GS1 element strings and Digital Link URIs come from scanners and the web.
//! Parsing must never panic, and whatever parses must round-trip.
#![no_main]
use anoomark_gs1::Message;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    for input in [
        data.to_string(),
        format!("https://id.gs1.org/{data}"),
        format!("(01)09520123456788{data}"),
    ] {
        let Ok(m) = Message::parse(&input) else {
            continue;
        };
        let again = Message::parse(&m.to_bracketed()).expect("bracketed output parses");
        assert_eq!(again.elements().len(), m.elements().len());
        if let Ok(uri) = m.to_digital_link("https://id.gs1.org") {
            let back = Message::parse_digital_link(&uri).expect("own Digital Link URI parses");
            assert_eq!(back.elements().len(), m.elements().len());
        }
        let _ = Message::parse(&m.to_barcode_data());
    }
});
