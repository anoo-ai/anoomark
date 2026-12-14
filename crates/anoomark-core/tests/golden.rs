// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Golden test: the checked-in example ZPL must match what the compiler
//! produces today. Regenerate with:
//! `cargo run -p anoomark-cli -- compile examples/templates/product-serial-4x2.json \
//!   -d examples/templates/product-serial-4x2.data.json -o examples/product-serial-4x2.zpl`

use anoomark_core::{Data, Template};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");

#[test]
fn product_serial_example_matches_golden() {
    let read = |p: &str| std::fs::read_to_string(format!("{ROOT}/{p}")).unwrap();
    let t = Template::from_json(&read("templates/product-serial-4x2.json")).unwrap();
    let data: Data = serde_json::from_str(&read("templates/product-serial-4x2.data.json")).unwrap();
    let got = t.compile_zpl(&data, 203).unwrap();
    assert_eq!(
        got.replace("\r\n", "\n"),
        read("product-serial-4x2.zpl").replace("\r\n", "\n")
    );
}
