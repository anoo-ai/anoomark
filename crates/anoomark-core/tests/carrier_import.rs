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

/// Each text on the label with the box it prints in (dots, rotation
/// applied). Text that lies wholly off the label prints nowhere and is left
/// out.
fn texts(l: &Label) -> Vec<(f64, f64, f64, f64, String)> {
    let mut t: Vec<_> = l
        .shapes
        .iter()
        .map(|s| match s {
            Shape::Paint { shape, .. } => &**shape,
            s => s,
        })
        .filter_map(|s| match s {
            Shape::Text { text, .. } if !text.trim().is_empty() => {
                let (x, y, w, h) = s.bounds();
                let on_label = x + w > 0.0 && y + h > 0.0 && x < l.width && y < l.height;
                on_label.then(|| (x, y, w, h, text.trim().to_string()))
            }
            _ => None,
        })
        .collect();
    t.sort_by(|a, b| {
        a.4.cmp(&b.4)
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    t
}

/// The same texts in the same places: within a dot, and the length of a
/// line within 1% (a default character width that is not a whole number
/// of dots compiles to the nearest whole dot).
fn same_texts(name: &str, a: &Label, b: &Label) {
    let (ta, tb) = (texts(a), texts(b));
    assert_eq!(ta.len(), tb.len(), "{name}: number of texts");
    for (p, q) in ta.iter().zip(&tb) {
        let slack = |u: f64| 1.0 + u.abs() * 0.01;
        let close = [
            (p.0, q.0, slack(p.2.max(p.3))),
            (p.1, q.1, slack(p.2.max(p.3))),
        ]
        .iter()
        .chain(&[(p.2, q.2, slack(p.2)), (p.3, q.3, slack(p.3))])
        .all(|(u, v, s)| (u - v).abs() <= *s);
        assert!(
            p.4 == q.4 && close,
            "{name}: text moved: {p:?} became {q:?}"
        );
    }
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
    same_texts(name, &a, &b);
}

const GS1: &str = "do not form one GS1 message";

#[test]
fn all_carrier_labels() {
    let cases: &[(&str, &[&str])] = &[
        ("amazon", &[]),
        ("bstc", &[]),
        ("dbs", &["not valid GS1 data"]),
        ("dhlpaket", &[GS1]),
        ("dhlparceluk", &[]),
        ("dpdpl", &[]),
        ("fedex", &[]),
        ("glscz", &["left out: character '>' cannot be encoded"]),
        ("glsdk_return", &[]),
        ("icapaket", &[]),
        ("pnldpd", &[]),
        ("pocztex", &[]),
        ("porterbuddy", &[]),
        ("posten", &[]),
        ("return_qrcode", &[]),
        ("swisspost", &[]),
        ("ups", &[]),
        ("ups_surepost", &[]),
        ("usps", &[GS1]),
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
