// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Regression: the license plate label that Dynamics 365 sent during the
//! live mobile receiving test (docs/poc/results.md) previewed with its
//! captions run into their values, because every character of font 0 had
//! the same advance: "Item: " (with D365's trailing space) came out wider
//! than the 109 dots the layout leaves before "A0001". See
//! tests/fixtures/d365/README.md for where the file comes from.

use anoomark_zpl::{render, text_width, Label, Shape};
use rxing::{BarcodeFormat, DecodeHints};

const ZPL: &str = include_str!("fixtures/d365/mobile-receiving-license-plate.zpl");

/// (left, right, top, text) of every text field; the right edge is where
/// its last visible glyph ends (trailing spaces draw nothing).
fn texts(l: &Label) -> Vec<(f64, f64, f64, String)> {
    l.shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text {
                x,
                y,
                h,
                w,
                mono,
                text,
                ..
            } => Some((
                *x,
                x + text_width(*h, *w, *mono, text.trim_end()),
                *y,
                text.clone(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn captions_end_before_their_values() {
    let l = render(ZPL, 203);
    assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    assert_eq!((l.width, l.height), (831.0, 609.0));
    let t = texts(&l);
    let find = |s: &str| {
        t.iter()
            .find(|f| f.3 == s)
            .unwrap_or_else(|| panic!("{s:?} not in {t:?}"))
            .clone()
    };
    for (caption, value) in [("Item: ", "A0001 "), ("Qty:", "10.00")] {
        let (c, v) = (find(caption), find(value));
        assert_eq!(c.2, v.2, "{caption:?} and {value:?} share a line");
        let visible = c.0 + text_width(42.0, 43.0, false, caption.trim_end());
        // A clear gap between the caption's last glyph and the value, as on
        // the printed label (the layout puts every value at x = 128).
        assert!(
            visible + 4.0 <= v.0,
            "{caption:?} ends at {visible:.1}, value starts at {}",
            v.0
        );
    }
    // No two text fields on the label overlap.
    for (i, a) in t.iter().enumerate() {
        for b in &t[i + 1..] {
            let same_line = (a.2 - b.2).abs() < 1.0;
            let apart = a.1 <= b.0 || b.1 <= a.0;
            assert!(!same_line || apart, "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn svg_stretches_text_to_the_same_width() {
    let svg = render(ZPL, 203).to_svg();
    let item = svg
        .lines()
        .find(|l| l.contains(">Item:</text>"))
        .expect("Item caption in SVG");
    let len: f64 = item
        .split("textLength=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .and_then(|s| s.parse().ok())
        .expect("textLength");
    assert!(19.0 + len <= 128.0, "SVG caption is {len} dots wide");
}

#[test]
fn license_plate_barcode_reads_back() {
    let l = render(ZPL, 203);
    let r = l.rasterize(1.0);
    let (x0, y0, w, h, m) = (100usize, 330usize, 600usize, 210usize, 20usize);
    let (ww, hh) = (w + 2 * m, h + 2 * m);
    let mut luma = vec![255u8; ww * hh];
    for y in 0..h {
        for x in 0..w {
            if r.get(x0 + x, y0 + y) {
                luma[(y + m) * ww + x + m] = 0;
            }
        }
    }
    let text = rxing::helpers::detect_in_luma_with_hints(
        luma,
        ww as u32,
        hh as u32,
        Some(BarcodeFormat::CODE_128),
        &mut DecodeHints::default(),
    )
    .expect("Code 128 reads")
    .getText()
    .to_string();
    assert_eq!(text, "000USMF-0000000055");
}
