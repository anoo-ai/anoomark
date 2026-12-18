// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Migration check on real carrier labels (anonymised test shipments from
//! the MIT-licensed zebrash project, see
//! crates/anoomark-zpl/tests/fixtures/carriers/README.md): each label is
//! imported into a template and compiled back, and the compiled label must
//! print the same bars, boxes, symbols and graphics as the original, dot
//! for dot, with the same text.

use anoomark_core::{import_zpl, Data};
use anoomark_zpl::{render, Label, Shape};

fn texts(l: &Label) -> Vec<String> {
    let mut t: Vec<String> = l
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text { text, .. } => Some(text.trim().to_string()),
            Shape::Paint { shape, .. } => match &**shape {
                Shape::Text { text, .. } => Some(text.trim().to_string()),
                _ => None,
            },
            _ => None,
        })
        .filter(|t| !t.is_empty())
        .collect();
    t.sort();
    t
}

fn round_trip(name: &str, allowed: &[&str]) {
    let path = format!(
        "{}/../anoomark-zpl/tests/fixtures/carriers/{name}.zpl",
        env!("CARGO_MANIFEST_DIR")
    );
    let zpl = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    let imp = import_zpl(&zpl, 203, name);
    for w in &imp.warnings {
        assert!(
            allowed.iter().any(|a| w.contains(a)),
            "{name}: unexpected import warning {w}"
        );
    }
    let compiled = imp
        .template
        .compile_zpl(&Data::new(), 203)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let (a, b) = (render(&zpl, 203), render(&compiled, 203));
    let (ra, rb) = (a.rasterize(1.0), b.rasterize(1.0));
    assert_eq!((ra.width, ra.height), (rb.width, rb.height), "{name}: size");
    let diff = ra
        .pixels
        .iter()
        .zip(&rb.pixels)
        .filter(|(p, q)| p != q)
        .count();
    assert_eq!(
        diff, 0,
        "{name}: {diff} dots differ after import and compile"
    );
    assert_eq!(texts(&a), texts(&b), "{name}: text");
}

const FONTS: &str = "mapped to the scalable font 0";
const GS1: &str = "do not form one GS1 message";

#[test]
fn all_carrier_labels() {
    let cases: &[(&str, &[&str])] = &[
        ("amazon", &[]),
        ("bstc", &[]),
        ("dbs", &["not valid GS1 data"]),
        ("dhlpaket", &[GS1]),
        ("dhlparceluk", &[FONTS]),
        ("dpdpl", &[FONTS]),
        ("fedex", &[FONTS]),
        ("glscz", &["left out: character '>' cannot be encoded"]),
        ("glsdk_return", &[]),
        ("icapaket", &[FONTS]),
        ("pnldpd", &[]),
        ("pocztex", &[]),
        ("porterbuddy", &[FONTS]),
        ("posten", &[]),
        ("return_qrcode", &[FONTS]),
        ("swisspost", &[]),
        ("ups", &[]),
        ("ups_surepost", &[]),
        ("usps", &[FONTS, GS1]),
    ];
    let mut failures = Vec::new();
    for (name, allowed) in cases {
        if let Err(e) = std::panic::catch_unwind(|| round_trip(name, allowed)) {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            failures.push(msg.lines().next().unwrap_or("").to_string());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
