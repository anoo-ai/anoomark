// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Every symbology the previewer draws is rasterised and read back with
//! an independent decoder (rxing, the Rust port of ZXing), so a wrong bar
//! or module fails here, not on a scanner in a warehouse.

use rxing::{BarcodeFormat, DecodeHints};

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

/// Render `zpl`, rasterise at `scale`, decode one symbol of `format`.
fn read(zpl: &str, format: BarcodeFormat, scale: f64) -> String {
    let label = anoomark_zpl::render(zpl, 203);
    assert!(label.warnings.is_empty(), "{:?}", label.warnings);
    let (luma, w, h) = label.rasterize(scale).to_luma(20);
    let mut hints = DecodeHints::default();
    rxing::helpers::detect_in_luma_with_hints(luma, w as u32, h as u32, Some(format), &mut hints)
        .unwrap_or_else(|e| panic!("{format:?} not read from {zpl}: {e}"))
        .getText()
        .to_string()
}

#[test]
fn code39_reads_back() {
    let zpl = "^XA^PW600^LL200^BY2,3,80^FO20,20^B3N,N,80,Y,N^FDP12345-ABC^FS^XZ";
    assert_eq!(read(zpl, BarcodeFormat::CODE_39, 1.0), "P12345-ABC");
}

#[test]
fn code39_with_check_reads_back() {
    let zpl = "^XA^PW600^LL200^BY2,2.5,80^FO20,20^B3N,Y,80^FDABC 123^FS^XZ";
    // The reader returns the check character with the data.
    let t = read(zpl, BarcodeFormat::CODE_39, 1.0);
    assert!(t.starts_with("ABC 123") && t.len() == 8, "{t}");
}

#[test]
fn itf14_reads_back() {
    let zpl = "^XA^PW800^LL300^BY3,2.5,120^FO40,40^B2N,120,Y,N,N^FD10614141000019^FS^XZ";
    assert_eq!(read(zpl, BarcodeFormat::ITF, 1.0), "10614141000019");
}

#[test]
fn pdf417_reads_back() {
    let zpl = "^XA^PW800^LL400^BY2^FO20,20^B7N,4,3,6^FDSHIP 0001234567 TO WAREHOUSE 7^FS^XZ";
    assert_eq!(
        read(zpl, BarcodeFormat::PDF_417, 1.0),
        "SHIP 0001234567 TO WAREHOUSE 7"
    );
}

#[test]
fn maxicode_mode2_reads_back() {
    // Class of service 001, country 840, ZIP 98402-0000, then a structured
    // carrier message (ANSI MH10.8.3 format 01, transport header 96).
    let zpl = "^XA^PW300^LL300^FO0,0^BD2^FH_^FD001840984020000[)>_1E01_1D96TRK0000000001_1DSCAC_1D123456_1D350_1D_1D1/1_1D10_1DY_1D_1DTACOMA_1DWA_1E_04^FS^XZ";
    let t = read_maxicode(&anoomark_zpl::render(zpl, 203), (0.0, 0.0));
    assert_eq!(
        t,
        "[)>\u{1e}01\u{1d}96984020000\u{1d}840\u{1d}001\u{1d}TRK0000000001\u{1d}SCAC\u{1d}123456\u{1d}350\u{1d}\u{1d}1/1\u{1d}10\u{1d}Y\u{1d}\u{1d}TACOMA\u{1d}WA\u{1e}\u{4}"
    );
}

#[test]
fn maxicode_mode3_and_4_read_back() {
    let zpl = "^XA^PW300^LL300^FO0,0^BD3^FD001124V6B1A2Hello, mixed Case 123456789012!^FS^XZ";
    let t = read_maxicode(&anoomark_zpl::render(zpl, 203), (0.0, 0.0));
    assert_eq!(
        t,
        "V6B1A2\u{1d}124\u{1d}001\u{1d}Hello, mixed Case 123456789012!"
    );
    let zpl = "^XA^PW300^LL300^FO0,0^BD4^FDhttps://example.com/p/ABC-123?x=1^FS^XZ";
    assert_eq!(
        read_maxicode(&anoomark_zpl::render(zpl, 203), (0.0, 0.0)),
        "https://example.com/p/ABC-123?x=1"
    );
}

#[test]
fn maxicode_offset_reads_back() {
    let zpl = "^XA^PW400^LL400^FO40,40^BD2,1,1^FH_^FD001840837091234[)>_1E01_1D96TRK0000000001_1DSCAC_1D123456_1D350_1D_1D1/1_1D10_1DY_1D_1DBOISE_1DID_1E_04^FS^XZ";
    let t = read_maxicode(&anoomark_zpl::render(zpl, 203), (40.0, 40.0));
    assert!(t.contains("BOISE"), "{t}");
}

#[test]
fn pdf417_compaction_modes_and_shapes_read_back() {
    for (params, data) in [
        // Text with every sub-mode: upper, lower, mixed, punctuation.
        ("4,2,5", "Mixed case: a@b.com; [x] {y} 12 #3 ok!"),
        // A long digit run switches to numeric compaction and back.
        ("4,4,6", "PO 4500017731 SSCC 006141411234567890 END"),
        // Fixed rows, automatic columns.
        ("4,3,,10", "ROWS FIXED AT TEN"),
        // Security level 8, automatic shape.
        ("4,8", "HIGH SECURITY"),
        // Truncated PDF417.
        ("4,2,4,,Y", "TRUNCATED SYMBOL 42"),
    ] {
        let zpl = format!("^XA^PW1200^LL1200^BY2^FO20,20^B7N,{params}^FD{data}^FS^XZ");
        assert_eq!(
            read(&zpl, BarcodeFormat::PDF_417, 1.0),
            data,
            "^B7N,{params}"
        );
    }
    // Bytes outside text compaction (via ^FH), in byte compaction.
    let zpl = "^XA^PW1200^LL1200^BY2^FO20,20^B7N,4,2,6^FH_^FDA_01_02_03_04_05_06_07B^FS^XZ";
    assert_eq!(
        read(zpl, BarcodeFormat::PDF_417, 1.0),
        "A\u{1}\u{2}\u{3}\u{4}\u{5}\u{6}\u{7}B"
    );
}

#[test]
fn aztec_sizes_and_modes_read_back() {
    // Upper, lower, mixed, punctuation and digit modes, binary shift, and
    // the ZPL size parameter: default, error percentage, compact and
    // full-range layers, in every orientation.
    let cases = [
        ("HELLO WORLD", "0"),
        ("Hello, World! 2026-12-18 #42", "0"),
        ("https://example.com/track?id=ABC123&x=1", "50"),
        ("parcel@example.com ~ ^_|\\ 0123456789", "104"),
        ("1Z999AA10123456784", "205"),
        ("PostNord [)>\u{1e}01\u{1d}02 \u{1d}03015151800000", "219"),
    ];
    for (data, size) in cases {
        for o in ["N", "R", "I", "B"] {
            let zpl = format!(
                "^XA^PW520^LL520^FO40,40^BO{o},4,N,{size}^FH^FD{}^FS^XZ",
                hex_escape(data)
            );
            assert_eq!(read_pure(&zpl, BarcodeFormat::AZTEC), data, "{zpl}");
        }
    }
    let l = anoomark_zpl::render(
        "^XA^FO0,0^BON,2,N,101^FD0123456789012345678901234567890123456789^FS^XZ",
        203,
    );
    assert_eq!(l.warnings.len(), 1, "too long for one compact layer");
}

/// Decode a label that holds one symbol and nothing else, cropped to the
/// symbol (rxing's Aztec detector starts from the image centre).
fn read_pure(zpl: &str, format: BarcodeFormat) -> String {
    let label = anoomark_zpl::render(zpl, 203);
    assert!(label.warnings.is_empty(), "{:?}", label.warnings);
    let r = label.rasterize(1.0);
    let dark: Vec<(usize, usize)> = (0..r.height)
        .flat_map(|y| (0..r.width).map(move |x| (x, y)))
        .filter(|&(x, y)| r.get(x, y))
        .collect();
    let x0 = dark.iter().map(|p| p.0).min().unwrap();
    let x1 = dark.iter().map(|p| p.0).max().unwrap();
    let y0 = dark.iter().map(|p| p.1).min().unwrap();
    let y1 = dark.iter().map(|p| p.1).max().unwrap();
    let m = 16;
    let (w, h) = (x1 - x0 + 1 + 2 * m, y1 - y0 + 1 + 2 * m);
    let mut luma = vec![255u8; w * h];
    for &(x, y) in &dark {
        luma[(y - y0 + m) * w + x - x0 + m] = 0;
    }
    let mut hints = DecodeHints::default();
    rxing::helpers::detect_in_luma_with_hints(luma, w as u32, h as u32, Some(format), &mut hints)
        .unwrap_or_else(|e| panic!("{format:?} not read from {zpl}: {e}"))
        .getText()
        .to_string()
}

fn hex_escape(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_control() || c == '_' || c == '^' || c == '~' {
                format!("_{:02X}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}
