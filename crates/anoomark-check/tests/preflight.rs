// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! The preflight check passes every real-world label in the repository,
//! reads back every barcode on them, and catches deliberately broken labels
//! with a clear reason.

use anoomark_check::{check, check_zpl, Report, Severity};

fn zpl_files(dir: &str) -> Vec<(String, String)> {
    let root = format!("{}/../../{dir}", env!("CARGO_MANIFEST_DIR"));
    let mut out: Vec<(String, String)> = std::fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{root}: {e}"))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "zpl"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (
                name,
                String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned(),
            )
        })
        .collect();
    out.sort();
    out
}

fn codes(r: &Report, severity: Severity) -> Vec<&'static str> {
    r.findings
        .iter()
        .filter(|f| f.severity == severity)
        .map(|f| f.code)
        .collect()
}

/// Every barcode that can be read back was, with the expected data.
fn all_read(name: &str, r: &Report) {
    let maxicodes = r
        .symbols
        .iter()
        .filter(|s| s.symbology == "MaxiCode")
        .count();
    assert_eq!(
        r.symbols_read + maxicodes,
        r.symbols.len(),
        "{name}: {}",
        r.to_text()
    );
}

#[test]
fn real_world_labels_pass() {
    let files = zpl_files("examples/real-world");
    assert_eq!(files.len(), 10);
    for (name, zpl) in files {
        let r = check_zpl(&zpl, 203);
        assert!(r.passed(), "{name}: {}", r.to_text());
        assert!(!r.symbols.is_empty(), "{name}: no barcodes found");
        all_read(&name, &r);
    }
}

#[test]
fn example_labels_pass() {
    let files = zpl_files("examples/labels");
    assert_eq!(files.len(), 10);
    for (name, zpl) in files {
        let r = check_zpl(&zpl, 203);
        assert!(r.passed(), "{name}: {}", r.to_text());
        all_read(&name, &r);
    }
}

#[test]
fn carrier_labels_pass_except_the_crossed_out_barcode() {
    let files = zpl_files("crates/anoomark-zpl/tests/fixtures/carriers");
    assert_eq!(files.len(), 19);
    for (name, zpl) in files {
        let r = check_zpl(&zpl, 203);
        if name == "dbs.zpl" {
            // A "TEST LABEL" graphic is printed across the postcode
            // barcode, on paper too: it really does not scan.
            assert_eq!(
                codes(&r, Severity::Error),
                ["unreadable"],
                "{}",
                r.to_text()
            );
            assert!(r.findings[0].message.contains("42053238"));
            continue;
        }
        assert!(r.passed(), "{name}: {}", r.to_text());
        all_read(&name, &r);
    }
}

#[test]
fn clean_label_has_no_findings() {
    let r = check_zpl(
        "^XA^PW609^LL406^FO80,60^BY3^BCN,120,Y,N,N^FDAB-12345^FS\
         ^FO420,220^BQN,2,5^FDQA,https://example.com/p/1^FS^XZ",
        203,
    );
    assert!(r.findings.is_empty(), "{}", r.to_text());
    assert_eq!(r.symbols_read, 2);
    assert_eq!(r.size_mm, [76.2, 50.8]);
    assert_eq!(r.symbols[0].x_dimension_mm, 0.38);
    assert_eq!(r.symbols[0].read.as_deref(), Some("AB-12345"));
}

#[test]
fn barcode_past_the_edge_is_an_error() {
    let r = check_zpl(
        "^XA^PW406^LL203^FO250,40^BY3^BCN,80,Y,N,N^FDAB-12345^FS^XZ",
        203,
    );
    assert!(
        codes(&r, Severity::Error).contains(&"off_label"),
        "{}",
        r.to_text()
    );
    assert!(!r.passed());
}

#[test]
fn box_across_barcode_makes_it_unreadable() {
    let r = check_zpl(
        "^XA^PW609^LL406^FO60,60^BY3^BCN,120,N,N,N^FDAB-12345^FS^FO150,50^GB40,140,40^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&r, Severity::Error),
        ["unreadable"],
        "{}",
        r.to_text()
    );
}

#[test]
fn thin_bars_warn() {
    let r = check_zpl(
        "^XA^PW609^LL406^FO60,60^BY1^BCN,80,N,N,N^FDAB-12345^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&r, Severity::Warning),
        ["thin_bars"],
        "{}",
        r.to_text()
    );
    // Two dots at 300 dpi is 0.17 mm: still thin. Three is fine.
    let r = check_zpl(
        "^XA^PW900^LL600^FO90,90^BY2^BCN,80,N,N,N^FDAB-12345^FS^XZ",
        300,
    );
    assert_eq!(
        codes(&r, Severity::Warning),
        ["thin_bars"],
        "{}",
        r.to_text()
    );
    let r = check_zpl(
        "^XA^PW900^LL600^FO90,90^BY3^BCN,80,N,N,N^FDAB-12345^FS^XZ",
        300,
    );
    assert!(r.findings.is_empty(), "{}", r.to_text());
}

#[test]
fn quiet_zone_intrusions_warn() {
    // A box 10 dots left of the bars: Code 128 needs 10 modules (30 dots).
    let r = check_zpl(
        "^XA^PW609^LL406^FO100,60^BY3^BCN,120,N,N,N^FDAB-12345^FS^FO80,60^GB4,120,4^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&r, Severity::Warning),
        ["quiet_zone"],
        "{}",
        r.to_text()
    );
    assert!(r.findings[0].message.contains("lines or graphics"));
    // Text right next to the bars.
    let r = check_zpl(
        "^XA^PW812^LL406^FO200,60^BY3^BCN,120,N,N,N^FDAB-12345^FS^FO140,100^A0N,40,40^FDQTY^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&r, Severity::Warning),
        ["quiet_zone"],
        "{}",
        r.to_text()
    );
    assert!(r.findings[0].message.contains("\"QTY\""));
    // Too close to the label edge.
    let r = check_zpl(
        "^XA^PW609^LL406^FO8,60^BY3^BCN,120,N,N,N^FDAB-12345^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&r, Severity::Warning),
        ["quiet_zone"],
        "{}",
        r.to_text()
    );
    assert!(r.findings[0].message.contains("label edge"));
}

#[test]
fn gs1_check_digit_and_pairing() {
    let bad = check_zpl(
        "^XA^PW812^LL406^FO60,60^BY3^BCN,120,Y,N,N,D^FD(01)09520123456789^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&bad, Severity::Error),
        ["gs1_invalid"],
        "{}",
        bad.to_text()
    );
    assert!(bad.findings[0].message.contains("should be 8"));

    let good = check_zpl(
        "^XA^PW812^LL406^FO60,60^BY3^BCN,120,Y,N,N,D^FD(01)09520123456788(10)ABC1^FS^XZ",
        203,
    );
    assert!(good.findings.is_empty(), "{}", good.to_text());
    assert_eq!(
        good.symbols[0].gs1.as_deref(),
        Some("(01)09520123456788(10)ABC1")
    );

    // (37) needs (00) or (02) somewhere on the label.
    let unpaired = check_zpl(
        "^XA^PW812^LL406^FO60,60^BY3^BCN,120,Y,N,N,D^FD(37)12^FS^XZ",
        203,
    );
    assert_eq!(
        codes(&unpaired, Severity::Warning),
        ["gs1_label"],
        "{}",
        unpaired.to_text()
    );
}

#[test]
fn wrong_data_is_caught() {
    let mut label = anoomark_zpl::render(
        "^XA^PW609^LL406^FO60,60^BY3^BCN,120,N,N,N^FDAB-12345^FS^XZ",
        203,
    );
    label.symbols[0].data = Some("AB-12346".into());
    let r = check(&label);
    assert_eq!(
        codes(&r, Severity::Error),
        ["wrong_data"],
        "{}",
        r.to_text()
    );
    assert!(r.findings[0].message.contains("\"AB-12345\""));
}

#[test]
fn rotated_and_2d_symbols_read_back() {
    let r = check_zpl(
        "^XA^PW812^LL812^FO60,60^BY3^BCR,120,N,N,N^FDROT-90^FS\
         ^FO400,60^BXN,6,200^FDDM-001^FS\
         ^FO400,300^BON,6,N^FDAZ-001^FS\
         ^FO300,560^BY2^B7N,6,2^FDPDF-001^FS^XZ",
        203,
    );
    assert!(r.passed(), "{}", r.to_text());
    assert_eq!(r.symbols_read, 4, "{}", r.to_text());
}

#[test]
fn report_serializes_to_json() {
    let r = check_zpl(
        "^XA^PW406^LL203^FO250,40^BY3^BCN,80,Y,N,N^FDAB-12345^FS^XZ",
        203,
    );
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["findings"][0]["severity"], "error");
    assert_eq!(v["findings"][0]["code"], "off_label");
    assert_eq!(v["symbols"][0]["symbology"], "Code 128");
}
