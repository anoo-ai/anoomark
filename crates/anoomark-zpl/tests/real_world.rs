// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Stage 1 exit check: ten real-world label formats, written from public
//! standards and public ERP documentation (see examples/real-world/README.md),
//! preview with no warnings, and every barcode on them reads back with an
//! independent decoder (rxing, the Rust port of ZXing).

use anoomark_zpl::{render, Label, Paint, Shape};
use rxing::{BarcodeFormat, DecodeHints};

const GS: char = '\u{1d}';

fn label(name: &str, zpl: &str) -> Label {
    let l = render(zpl, 203);
    assert!(l.warnings.is_empty(), "{name}: {:?}", l.warnings);
    l
}

/// Sample a rendered MaxiCode at its module centres (ISO/IEC 16023 grid:
/// odd rows offset half a module) and decode the bits with rxing's
/// MaxiCode decoder. rxing's own image reader needs the symbol flush with
/// the image edge, so the sampling is done here.
fn read_maxicode(l: &anoomark_zpl::Label, origin: (f64, f64)) -> String {
    let r = l.rasterize(2.0);
    let p = 1.11 * 203.0 / 30.0;
    let row = p * 3f64.sqrt() / 2.0;
    let mut bits = rxing::common::BitMatrix::new(30, 33).unwrap();
    for gy in 0..33u32 {
        for gx in 0..30u32 {
            let cx = origin.0 + (f64::from(gx) + 0.5 + f64::from(gy % 2) * 0.5) * p;
            let cy = origin.1 + p / 3f64.sqrt() + f64::from(gy) * row;
            if r.get((cx * 2.0) as usize, (cy * 2.0) as usize) {
                bits.set(gx, gy);
            }
        }
    }
    rxing::maxicode::decoder::decode(&bits)
        .expect("MaxiCode decodes")
        .getText()
        .to_string()
}

/// Decode the symbol inside the box (x, y, w, h) in printer dots.
fn read(l: &Label, area: (usize, usize, usize, usize), format: BarcodeFormat) -> String {
    let r = l.rasterize(1.0);
    let (x0, y0, w, h) = area;
    let m = 20;
    let (ww, hh) = (w + 2 * m, h + 2 * m);
    let mut luma = vec![255u8; ww * hh];
    for y in 0..h {
        for x in 0..w {
            if r.get(x0 + x, y0 + y) {
                luma[(y + m) * ww + x + m] = 0;
            }
        }
    }
    // GS1 mode: FNC1 in first position is reported as the "]C1" prefix,
    // later ones as GS, as a GS1 scanner would.
    let mut hints = DecodeHints {
        AssumeGs1: Some(true),
        ..Default::default()
    };
    let text = rxing::helpers::detect_in_luma_with_hints(
        luma,
        ww as u32,
        hh as u32,
        Some(format),
        &mut hints,
    )
    .unwrap_or_else(|e| panic!("{format:?} not read in {area:?}: {e}"))
    .getText()
    .to_string();
    text.strip_prefix("]C1")
        .map_or(text.clone(), str::to_string)
}

fn texts(l: &Label) -> Vec<(String, f64)> {
    l.shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text { text, h, .. } => Some((text.trim().to_string(), *h)),
            _ => None,
        })
        .collect()
}

fn has_text(l: &Label, t: &str) -> f64 {
    texts(l)
        .into_iter()
        .find(|(s, _)| s == t)
        .unwrap_or_else(|| panic!("text {t:?} missing from {:?}", texts(l)))
        .1
}

macro_rules! fixture {
    ($f:literal) => {
        label(
            $f,
            include_str!(concat!("../../../examples/real-world/", $f)),
        )
    };
}

#[test]
fn d365_license_plate() {
    // Setup-only format first, then the label: the label is previewed.
    let l = fixture!("d365-license-plate.zpl");
    assert_eq!((l.width, l.height), (406.0, 203.0));
    assert_eq!(has_text(&l, "LP000123456"), 18.0, "bitmap font A at 2x");
    assert_eq!(
        read(&l, (0, 90, 406, 113), BarcodeFormat::CODE_128),
        "LP000123456"
    );
}

#[test]
fn d365_wave_carton_sscc() {
    // Starts with prefix changes (~CC/~CT) and a setup format.
    let l = fixture!("d365-wave-carton-sscc.zpl");
    has_text(&l, "Ship to:");
    has_text(&l, "(420) 83709");
    assert_eq!(
        read(&l, (30, 220, 380, 160), BarcodeFormat::CODE_128),
        "42083709"
    );
    assert_eq!(
        read(&l, (30, 840, 772, 320), BarcodeFormat::CODE_128),
        "00006141411234567890"
    );
}

#[test]
fn d365_container() {
    let l = fixture!("d365-container.zpl");
    assert_eq!(has_text(&l, "CONT-000231"), 51.0, "font T default size");
    has_text(&l, "Quantity");
    assert_eq!(
        read(&l, (0, 230, 812, 170), BarcodeFormat::CODE_39),
        "CONT-000231"
    );
}

#[test]
fn gs1_logistic_pallet() {
    let l = fixture!("gs1-logistic-pallet.zpl");
    assert_eq!(
        read(&l, (20, 430, 792, 220), BarcodeFormat::CODE_128),
        format!("02106141410000193748{GS}1527063010ABC123")
    );
    assert_eq!(
        read(&l, (20, 740, 792, 260), BarcodeFormat::CODE_128),
        "00006141411234567890"
    );
}

#[test]
fn itf14_case() {
    let l = fixture!("itf14-case.zpl");
    has_text(&l, "1 06 14141 00001 9");
    // Inside the bearer frame.
    assert_eq!(
        read(&l, (54, 130, 588, 180), BarcodeFormat::ITF),
        "10614141000019"
    );
}

#[test]
fn gs1_datamatrix_pharma() {
    let l = fixture!("gs1-datamatrix-pharma.zpl");
    has_text(&l, "(21) SN0000123456");
    assert_eq!(
        read(&l, (0, 0, 170, 200), BarcodeFormat::DATA_MATRIX),
        format!("01106141410000191728063010ABC123{GS}21SN0000123456")
    );
}

#[test]
fn parcel_maxicode_pdf417() {
    let l = fixture!("parcel-maxicode-pdf417.zpl");
    assert_eq!(
        read_maxicode(&l, (40.0, 320.0)),
        format!(
            "[)>\u{1e}01{GS}96837091234{GS}840{GS}001{GS}TRK0000000001{GS}SCAC{GS}123456{GS}350{GS}{GS}1/1{GS}10{GS}Y{GS}{GS}BOISE{GS}ID\u{1e}\u{4}"
        )
    );
    assert_eq!(
        read(&l, (60, 640, 700, 200), BarcodeFormat::CODE_128),
        "TRK0000000001"
    );
    assert_eq!(
        read(&l, (10, 880, 620, 140), BarcodeFormat::PDF_417),
        "SHIPMENT 0001;FROM 98402;TO 83709;WT 10LB;PCS 1/1;REF PO4500017731"
    );
    // Service text is reversed out of the black box.
    assert!(l.rasterize(1.0).get(340, 330), "box is black");
    assert!(l.shapes.iter().any(|s| matches!(
        s,
        Shape::Paint { paint: Paint::Reverse, shape } if matches!(&**shape, Shape::Text { text, .. } if text == "GND")
    )));
}

#[test]
fn aiag_b10_container() {
    let l = fixture!("aiag-b10-container.zpl");
    assert_eq!(has_text(&l, "BRACKET"), 36.0, "bitmap font D at 2x");
    for (y, want) in [
        (120, "P12345-ABC"),
        (370, "Q240"),
        (620, "V9876543"),
        (870, "S0001234567"),
    ] {
        assert_eq!(read(&l, (0, y, 812, 120), BarcodeFormat::CODE_39), want);
    }
}

#[test]
fn ghs_drum_rotated() {
    let l = fixture!("ghs-drum-rotated.zpl");
    // Rotated fields.
    assert!(l
        .shapes
        .iter()
        .any(|s| matches!(s, Shape::Text { text, rotation: 90, .. } if text == "NET 200 L DRUM")));
    assert!(l
        .shapes
        .iter()
        .any(|s| matches!(s, Shape::Text { text, rotation: 270, .. } if text == "PAGE 1")));
    // Diamonds, circle, ellipse, downloaded logo, rounded frame.
    let r = l.rasterize(1.0);
    assert!(r.get(90, 340), "diamond edge");
    assert!(r.get(41, 41), "logo frame from ~DG/^XG");
    assert!(!r.get(5, 5), "rounded frame corner is cut");
    assert_eq!(
        read(&l, (780, 160, 240, 240), BarcodeFormat::QR_CODE),
        "https://example.com/sds/ACME-100"
    );
}

#[test]
fn stored_format_recall() {
    // ^DF download + ^XF recall: values fill ^FN fields.
    let l = fixture!("stored-format-recall.zpl");
    has_text(&l, "Forklift charger");
    has_text(&l, "Maintenance");
    has_text(&l, "00001");
    let r = l.rasterize(1.0);
    assert!(r.get(21, 21), "compressed :Z64: logo");
    assert_eq!(
        read(&l, (12, 92, 382, 70), BarcodeFormat::CODE_128),
        "AST-000731"
    );
}
