// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Real carrier and retailer labels, as carrier systems produced them
//! (anonymised test shipments). The ZPL files come from the MIT-licensed
//! zebrash project (see tests/fixtures/carriers/README.md). Each label
//! previews with only the expected warnings, and every barcode on it reads
//! back with an independent decoder (rxing, the Rust port of ZXing) as the
//! data written in the ZPL.

use anoomark_zpl::{render, Label};
use rxing::{BarcodeFormat, DecodeHints};

const GS: &str = "\u{1d}";
const RS: &str = "\u{1e}";

fn label(name: &str, expected_warnings: &[&str]) -> Label {
    let path = format!(
        "{}/tests/fixtures/carriers/{name}.zpl",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = render(&String::from_utf8_lossy(&bytes), 203);
    // Whether a ^FB block overflows depends on glyph widths, which the
    // preview approximates; those warnings are left out here.
    let got: Vec<&str> = l
        .warnings
        .iter()
        .map(|w| w.message.as_str())
        .filter(|m| !m.starts_with("text needs more than"))
        .collect();
    assert_eq!(got, expected_warnings, "{name}: warnings");
    l
}

/// Decode the one symbol inside the box (x, y, w, h), in printer dots.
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
    let mut hints = DecodeHints {
        AssumeGs1: Some(true),
        TryHarder: Some(true),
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
        .or_else(|| text.strip_prefix("]d2"))
        .map_or(text.clone(), str::to_string)
}

/// Sample a MaxiCode at its module centres and decode the bits with rxing
/// (its image reader needs the symbol flush with the image edge).
fn read_maxicode(l: &Label, origin: (f64, f64)) -> String {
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

#[test]
fn amazon_carton() {
    let l = label("amazon", &[]);
    assert_eq!(
        read(&l, (430, 500, 380, 140), BarcodeFormat::CODE_39),
        "1AAAAAAA"
    );
    assert_eq!(
        read(&l, (100, 980, 712, 200), BarcodeFormat::CODE_128),
        "AMZNCC00000010000000"
    );
}

#[test]
fn bring_bstc_bars_drawn_as_boxes() {
    // The Code 39 symbol is drawn bar by bar with ^GB.
    let l = label("bstc", &[]);
    assert_eq!(
        read(
            &l,
            (0, 0, l.width as usize, l.height as usize),
            BarcodeFormat::CODE_39
        ),
        "BST000089132"
    );
}

#[test]
fn db_schenker() {
    let l = label("dbs", &[]);
    // The "TEST LABEL" graphic crosses the postcode barcode, on paper too,
    // so that field is read on its own. ^BC mode D with plain digits:
    // FNC1 first, then the data.
    let field = "^XA^FO242,1020^BY4^BCN,160,N,N,Y,D^FD42053238^FS^XZ";
    let path = format!(
        "{}/tests/fixtures/carriers/dbs.zpl",
        env!("CARGO_MANIFEST_DIR")
    );
    assert!(std::fs::read_to_string(path)
        .unwrap()
        .contains(&field[3..field.len() - 3]));
    assert_eq!(
        read(
            &render(field, 203),
            (200, 1012, 612, 172),
            BarcodeFormat::CODE_128
        ),
        "42053238"
    );
    assert_eq!(
        read(&l, (80, 1230, 732, 280), BarcodeFormat::CODE_128),
        "573313433000000000"
    );
}

#[test]
fn dhl_paket() {
    let l = label("dhlpaket", &[]);
    assert_eq!(
        read(&l, (40, 970, 772, 240), BarcodeFormat::CODE_128),
        "40327660015+99000942000000"
    );
    assert_eq!(
        read(&l, (80, 1240, 732, 240), BarcodeFormat::CODE_128),
        "222200000000000000"
    );
}

#[test]
fn dhl_parcel_uk_bars_drawn_as_boxes() {
    // A vertical Code 128 drawn bar by bar with ^GB, text at ^FWB.
    let l = label("dhlparceluk", &[]);
    assert_eq!(
        read(&l, (0, 190, 240, 830), BarcodeFormat::CODE_128),
        "AGL55655500001868043001"
    );
}

#[test]
fn dpd_poland_has_no_barcode_in_the_test_label() {
    let l = label("dpdpl", &[]);
    assert!(l.height >= 1200.0);
}

#[test]
fn fedex() {
    let l = label("fedex", &[]);
    let pdf = read(&l, (0, 405, 812, 420), BarcodeFormat::PDF_417);
    assert!(
        pdf.starts_with(&format!(
            "[)>{RS}01{GS}0211111{GS}840{GS}804{GS}271053820000{GS}FDEG"
        )),
        "{pdf:?}"
    );
    assert_eq!(
        read(&l, (40, 950, 772, 240), BarcodeFormat::CODE_128),
        "9632080400200044387500271053820000"
    );
}

#[test]
fn gls_czech() {
    // The carrier system sent Code 128 invocation codes (>;) to an
    // Interleaved 2 of 5 field, which holds digits only.
    label(
        "glscz",
        &["cannot encode Interleaved 2 of 5 data: character '>' cannot be encoded"],
    );
}

#[test]
fn gls_denmark_return() {
    // Reversed (^FR) symbols on a black box.
    let l = label("glsdk_return", &[]);
    assert_eq!(
        read(&l, (240, 180, 360, 300), BarcodeFormat::ITF),
        "063070246563"
    );
    let left = read(&l, (40, 190, 230, 220), BarcodeFormat::DATA_MATRIX);
    assert!(
        left.starts_with("ADK0063DK00262080000075208a15e1qVYOD3VO5SBBd"),
        "{left:?}"
    );
    let right = read(&l, (580, 190, 232, 220), BarcodeFormat::DATA_MATRIX);
    assert!(
        right.starts_with("A|Ingrid Tester|Per frediks allee 21|Copenhagen|"),
        "{right:?}"
    );
}

#[test]
fn ica_paket() {
    let l = label("icapaket", &[]);
    assert_eq!(
        read(&l, (0, 1200, 812, 280), BarcodeFormat::CODE_128),
        "00770000000000000000"
    );
}

#[test]
fn postnord_dpd_return_with_aztec() {
    let l = label("pnldpd", &[]);
    let aztec = read(&l, (495, 380, 320, 320), BarcodeFormat::AZTEC);
    assert!(
        aztec.starts_with(&format!(
            "[)>{RS}01{GS}02{GS}21000{GS}000{GS}000{GS}03015151800000{GS}GEOP"
        )),
        "{aztec:?}"
    );
    assert!(aztec.contains("logistics@ingrid.com"), "{aztec:?}");
    assert_eq!(
        read(&l, (40, 950, 772, 240), BarcodeFormat::CODE_128),
        "%002100003015151800000000000"
    );
}

#[test]
fn pocztex() {
    let l = label("pocztex", &[]);
    assert_eq!(
        read(&l, (150, 900, 662, 230), BarcodeFormat::CODE_128),
        "PX6719400000"
    );
    assert_eq!(
        read(&l, (20, 1040, 200, 200), BarcodeFormat::DATA_MATRIX),
        "PX6719400000"
    );
}

#[test]
fn porterbuddy() {
    let l = label("porterbuddy", &[]);
    let json = r#"{"orderId":"528173","pincode":"40259","parcels":1,"parcelId":"7f9753ad-a865-4769-94e9-7b9ef3c500e9"}"#;
    assert_eq!(read(&l, (30, 20, 300, 300), BarcodeFormat::QR_CODE), json);
    assert_eq!(read(&l, (230, 800, 500, 450), BarcodeFormat::QR_CODE), json);
    assert_eq!(
        read(&l, (20, 1240, 792, 240), BarcodeFormat::CODE_128),
        "011112230000002326"
    );
}

#[test]
fn posten_norway() {
    let l = label("posten", &[]);
    assert_eq!(
        read(&l, (100, 560, 712, 210), BarcodeFormat::CODE_39),
        "LB600000000NO"
    );
}

#[test]
fn return_qr_code() {
    let l = label("return_qrcode", &[]);
    assert_eq!(
        read(&l, (230, 330, 400, 400), BarcodeFormat::QR_CODE),
        "https://system.com/#0000000000:test@ingrid.com:merchant?languageCode=no"
    );
}

#[test]
fn swiss_post_rotated_code_128() {
    let l = label("swisspost", &[]);
    assert_eq!(
        read(&l, (440, 40, 260, 760), BarcodeFormat::CODE_128),
        "996000000000000000"
    );
}

#[test]
fn ups_standard_with_maxicode() {
    let l = label("ups", &[]);
    // ^LH10,12 shifts every field.
    assert_eq!(
        read(&l, (260, 520, 552, 150), BarcodeFormat::CODE_128),
        "4210405000"
    );
    assert_eq!(
        read(&l, (40, 790, 772, 240), BarcodeFormat::CODE_128),
        "1Z680RA4DL08720000"
    );
    // Mode 3: class of service 403, country 040 (Austria), postal code
    // "5000  " (six characters).
    let maxi = read_maxicode(&l, (30.0, 443.0));
    assert!(
        maxi.starts_with(&format!(
            "[)>{RS}01{GS}965000  {GS}040{GS}403{GS}1Z08720000{GS}UPSN{GS}680RA4"
        )),
        "{maxi:?}"
    );
    assert!(maxi.contains("HALLEIN"), "{maxi:?}");
}

#[test]
fn ups_surepost() {
    let l = label("ups_surepost", &[]);
    assert_eq!(
        read(&l, (60, 540, 752, 180), BarcodeFormat::CODE_128),
        "1Z4X7V81YW00000000"
    );
    assert_eq!(
        read(&l, (260, 310, 552, 140), BarcodeFormat::CODE_128),
        "420000000000"
    );
    let gs1 = format!("42000000{GS}92612903000000000000000000");
    assert_eq!(read(&l, (20, 990, 792, 190), BarcodeFormat::CODE_128), gs1);
    assert_eq!(
        read(&l, (20, 810, 240, 180), BarcodeFormat::DATA_MATRIX),
        gs1
    );
    let maxi = read_maxicode(&l, (30.0, 233.0));
    assert!(
        maxi.starts_with(&format!(
            "[)>{RS}01{GS}96000000000{GS}840{GS}988{GS}1Z00000000{GS}UPSN{GS}4X7V81"
        )),
        "{maxi:?}"
    );
}

#[test]
fn usps() {
    let l = label("usps", &[]);
    let gs1 = format!("42098028{GS}9205590303190000000000");
    assert_eq!(read(&l, (20, 820, 792, 200), BarcodeFormat::CODE_128), gs1);
    let dm = format!("42098028{GS}9205590303196500000000");
    assert_eq!(
        read(&l, (10, 585, 200, 200), BarcodeFormat::DATA_MATRIX),
        dm
    );
    assert_eq!(
        read(&l, (680, 1095, 132, 140), BarcodeFormat::DATA_MATRIX),
        dm
    );
}
