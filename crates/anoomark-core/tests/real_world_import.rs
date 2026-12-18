// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Migration check: each real-world label in `examples/real-world` is
//! imported into a template and compiled back to ZPL. The compiled label
//! must print the same dots as the original (bars, boxes, shapes and logos
//! compared pixel for pixel at printer resolution) and carry the same
//! text, and the template must also compile cleanly at 300 and 600 dpi.

use anoomark_core::{import_zpl, Data, Element};
use anoomark_zpl::{render, Label, Shape};

/// Text fields (rounded position, height and string), sorted.
fn texts(l: &Label) -> Vec<(i64, i64, i64, String)> {
    let mut t: Vec<_> = l
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text { x, y, h, text, .. } => Some((
                x.round() as i64,
                y.round() as i64,
                h.round() as i64,
                text.trim().to_string(),
            )),
            Shape::Paint { shape, .. } => match &**shape {
                Shape::Text { x, y, h, text, .. } => Some((
                    x.round() as i64,
                    y.round() as i64,
                    h.round() as i64,
                    text.trim().to_string(),
                )),
                _ => None,
            },
            _ => None,
        })
        .collect();
    t.sort();
    t
}

/// Import `file`, check the warnings, and compare the round trip.
fn round_trip(file: &str, zpl: &str, allowed: &[&str]) -> anoomark_core::Template {
    let imp = import_zpl(zpl, 203, "t");
    for w in &imp.warnings {
        assert!(
            allowed.iter().any(|a| w.contains(a)),
            "{file}: unexpected import warning {w}"
        );
    }
    let t = imp.template;
    let compiled = t
        .compile_zpl(&Data::new(), 203)
        .unwrap_or_else(|e| panic!("{file}: {e}"));
    let (a, b) = (render(zpl, 203), render(&compiled, 203));
    assert!(b.warnings.is_empty(), "{file}: {:?}", b.warnings);
    let (ra, rb) = (a.rasterize(1.0), b.rasterize(1.0));
    assert_eq!((ra.width, ra.height), (rb.width, rb.height), "{file}: size");
    let diff = ra
        .pixels
        .iter()
        .zip(&rb.pixels)
        .filter(|(p, q)| p != q)
        .count();
    assert_eq!(
        diff, 0,
        "{file}: {diff} dots differ after import and compile"
    );
    // Same strings; positions within a dot (mm rounding).
    let (ta, tb) = (texts(&a), texts(&b));
    assert_eq!(ta.len(), tb.len(), "{file}: text count");
    for (p, q) in ta.iter().zip(&tb) {
        assert_eq!(p.3, q.3, "{file}");
        assert!(
            (p.0 - q.0).abs() <= 1 && (p.1 - q.1).abs() <= 1 && (p.2 - q.2).abs() <= 1,
            "{file}: {p:?} vs {q:?}"
        );
    }
    for dpi in [300, 600] {
        let z = t
            .compile_zpl(&Data::new(), dpi)
            .unwrap_or_else(|e| panic!("{file} at {dpi} dpi: {e}"));
        let l = render(&z, dpi);
        assert!(l.warnings.is_empty(), "{file} at {dpi}: {:?}", l.warnings);
    }
    t
}

macro_rules! fixture {
    ($f:literal, $allowed:expr) => {
        round_trip(
            $f,
            include_str!(concat!("../../../examples/real-world/", $f)),
            $allowed,
        )
    };
}

const FONTS: &str = "mapped to the scalable font 0";

#[test]
fn d365_license_plate() {
    let t = fixture!("d365-license-plate.zpl", &[FONTS]);
    assert_eq!(t.elements.len(), 3, "setup-only format skipped");
}

#[test]
fn d365_wave_carton_sscc() {
    let t = fixture!("d365-wave-carton-sscc.zpl", &[]);
    // ">;>8" GS1 invocation codes become GS1 syntax.
    assert!(t.elements.iter().any(|e| matches!(e,
        Element::Barcode { content, .. } if content == "(00)006141411234567890")));
}

#[test]
fn d365_container() {
    fixture!("d365-container.zpl", &[FONTS]);
}

#[test]
fn gs1_logistic_pallet() {
    fixture!("gs1-logistic-pallet.zpl", &[]);
}

#[test]
fn itf14_case() {
    fixture!("itf14-case.zpl", &[]);
}

#[test]
fn gs1_datamatrix_pharma() {
    fixture!("gs1-datamatrix-pharma.zpl", &[]);
}

#[test]
fn parcel_maxicode_pdf417() {
    let t = fixture!("parcel-maxicode-pdf417.zpl", &[]);
    assert!(t
        .elements
        .iter()
        .any(|e| matches!(e, Element::Text { reverse: true, content, .. } if content == "GND")));
}

#[test]
fn aiag_b10_container() {
    fixture!("aiag-b10-container.zpl", &[FONTS]);
}

#[test]
fn ghs_drum_rotated() {
    let t = fixture!("ghs-drum-rotated.zpl", &[]);
    assert!(t
        .elements
        .iter()
        .any(|e| matches!(e, Element::Image { .. })));
    assert_eq!(
        t.elements
            .iter()
            .filter(|e| matches!(e, Element::Line { .. }))
            .count(),
        8
    );
}

#[test]
fn stored_format_recall() {
    let t = fixture!("stored-format-recall.zpl", &[FONTS, "^SN"]);
    // ^FN fields become template fields, with the recalled values as defaults.
    let f: Vec<(&str, Option<&str>)> = t
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.default.as_deref()))
        .collect();
    assert_eq!(
        f,
        vec![
            ("asset_name", Some("Forklift charger")),
            ("department", Some("Maintenance")),
            ("asset_id", Some("AST-000731")),
        ]
    );
}
