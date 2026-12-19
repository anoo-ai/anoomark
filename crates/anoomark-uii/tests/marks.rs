// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Marks in the forms MIL-STD-130 describes, read and written both ways.

use anoomark_uii::{visible, Construct, Enterprise, Error, Format, Iac, Mark, Uii, EOT, GS, RS};

fn uii(input: &str) -> String {
    Mark::parse(input)
        .unwrap()
        .uii()
        .unwrap()
        .as_str()
        .to_string()
}

#[test]
fn format_06_construct_2() {
    assert_eq!(
        uii("[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>"),
        "D1HLD9ABCDE000001"
    );
}

#[test]
fn real_separators_and_missing_eot() {
    let s = format!("[)>{RS}06{GS}17V1HLD9{GS}1PABCDE{GS}S000001{RS}");
    assert_eq!(uii(&s), "D1HLD9ABCDE000001");
    let s = format!("[)>{RS}06{GS}17V1HLD9{GS}1PABCDE{GS}S000001{RS}{EOT}\r\n");
    assert_eq!(uii(&s), "D1HLD9ABCDE000001");
}

#[test]
fn format_06_single_element() {
    let u = Mark::parse("[)><RS>06<GS>25SD1HLD9ABCDE000001<RS><EOT>")
        .unwrap()
        .uii()
        .unwrap();
    assert_eq!(u.as_str(), "D1HLD9ABCDE000001");
    assert_eq!(u.construct(), None);
    assert_eq!(uii("[)><RS>06<GS>18S1HLD9000001<RS><EOT>"), "D1HLD9000001");
}

#[test]
fn format_06_construct_1_duns_and_dodaac() {
    let u = Mark::parse("[)><RS>06<GS>12V123456789<GS>S7788<RS><EOT>")
        .unwrap()
        .uii()
        .unwrap();
    assert_eq!(u.as_str(), "UN1234567897788");
    assert_eq!(u.construct(), Some(Construct::One));
    assert_eq!(u.enterprise().unwrap().iac(), Iac::Duns);
    assert_eq!(
        uii("[)><RS>06<GS>18VLDX09H1A<GS>1PPN-1/A<GS>S42<RS><EOT>"),
        "LDX09H1APN-1/A42"
    );
}

#[test]
fn format_12_and_dd() {
    // The ATA example: manufacturer CAGE 12345, part 98765, serial 0001.
    assert_eq!(
        uii("[)><RS>12<GS>MFR 12345<GS>PNO 98765<GS>SEQ 0001<RS><EOT>"),
        "D12345987650001"
    );
    assert_eq!(
        uii("[)><RS>DD<GS>MFR 12345<GS>PNO 98765<GS>SER 0001<RS><EOT>"),
        "D12345987650001"
    );
    assert_eq!(
        uii("[)><RS>12<GS>UID D1HLD9ABCDE000001<RS><EOT>"),
        "D1HLD9ABCDE000001"
    );
}

#[test]
fn format_05_giai() {
    let m = Mark::parse("[)><RS>05<GS>8004095201234ABC123<RS><EOT>").unwrap();
    assert_eq!(m.uii().unwrap().as_str(), "095201234ABC123");
    let err = Mark::parse("[)><RS>05<GS>0109520123456788<RS><EOT>")
        .unwrap()
        .uii();
    assert!(matches!(err, Err(Error::Incomplete(_))));
}

#[test]
fn build_and_read_back_every_format() {
    let cases = [
        Uii::construct2(Enterprise::cage("1HLD9").unwrap(), "ABCDE", "000001").unwrap(),
        Uii::construct1(Enterprise::cage("0ABC1").unwrap(), "SN-77/4").unwrap(),
        Uii::construct2(Enterprise::duns("123456789").unwrap(), "P1", "S1").unwrap(),
        Uii::construct1(Enterprise::dodaac("X09H1A").unwrap(), "000123").unwrap(),
        Uii::construct2(Enterprise::dodaac("X09H1A").unwrap(), "P1", "S1").unwrap(),
    ];
    for u in &cases {
        for f in [Format::DataIdentifiers, Format::TextElements] {
            let msg = u.to_message(f);
            let back = Mark::parse(&msg).unwrap().uii().unwrap();
            assert_eq!(back.as_str(), u.as_str(), "{}", visible(&msg));
        }
    }
    let g = Uii::giai("095201234ABC123").unwrap();
    assert_eq!(
        Mark::parse(&g.to_message(Format::Gs1))
            .unwrap()
            .uii()
            .unwrap(),
        g
    );
}

#[test]
fn written_messages() {
    let c2 = Uii::construct2(Enterprise::cage("1HLD9").unwrap(), "ABCDE", "000001").unwrap();
    assert_eq!(
        visible(&c2.to_message(Format::TextElements)),
        "[)><RS>12<GS>MFR 1HLD9<GS>PNO ABCDE<GS>SER 000001<RS><EOT>"
    );
    let c1 = Uii::construct1(Enterprise::cage("1HLD9").unwrap(), "000001").unwrap();
    assert_eq!(
        visible(&c1.to_message(Format::DataIdentifiers)),
        "[)><RS>06<GS>25SD1HLD9000001<RS><EOT>"
    );
    assert_eq!(
        c2.to_zpl(Format::DataIdentifiers, 8),
        "^BXN,8,200,,,,_^FD[)>_d03006_d02917V1HLD9_d0291PABCDE_d029S000001_d030_d004^FS"
    );
}

#[test]
fn rejects_bad_values() {
    let cage = || Enterprise::cage("1HLD9").unwrap();
    assert!(matches!(
        Enterprise::cage("1hld9"),
        Err(Error::Enterprise { .. })
    ));
    assert!(matches!(
        Enterprise::cage("1HLD"),
        Err(Error::Enterprise { .. })
    ));
    assert!(matches!(
        Enterprise::duns("12345678A"),
        Err(Error::Enterprise { .. })
    ));
    assert!(matches!(
        Uii::construct2(cage(), "ab", "1"),
        Err(Error::Charset { .. })
    ));
    assert!(matches!(
        Uii::construct2(cage(), "A B", "1"),
        Err(Error::Charset { .. })
    ));
    assert!(matches!(Uii::construct1(cage(), ""), Err(Error::Empty(_))));
    let long = "1".repeat(45);
    assert!(matches!(
        Uii::construct1(cage(), &long),
        Err(Error::TooLong(_))
    ));
    assert!(Uii::construct1(cage(), &"1".repeat(44)).is_ok());
    assert!(matches!(
        Uii::from_concatenated("XY123"),
        Err(Error::UnknownIac(_))
    ));
}

#[test]
fn rejects_bad_marks() {
    let e = |s: &str| Mark::parse(s).and_then(|m| m.uii()).unwrap_err();
    assert!(matches!(e("17V1HLD9"), Error::Envelope(_)));
    assert!(matches!(e("[)><RS>07<GS>X<RS><EOT>"), Error::Envelope(_)));
    assert!(matches!(
        e("[)><RS>06<GS>17V1HLD9<GS>1PA<RS><EOT>"),
        Error::Incomplete(_)
    ));
    assert!(matches!(
        e("[)><RS>06<GS>1PA<GS>S1<RS><EOT>"),
        Error::Incomplete(_)
    ));
    assert!(matches!(
        e("[)><RS>06<GS>17V1HLD9<GS>12V123456789<GS>S1<RS><EOT>"),
        Error::Ambiguous(_)
    ));
    assert!(matches!(
        e("[)><RS>06<GS>17V1HLD9<GS>S1<GS>S2<RS><EOT>"),
        Error::Ambiguous(_)
    ));
    assert!(matches!(
        e("[)><RS>12<GS>MFR1HLD9<RS><EOT>"),
        Error::Envelope(_)
    ));
}

#[test]
fn reports_unused_elements() {
    let m =
        Mark::parse("[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<GS>16D20261219<RS><EOT>").unwrap();
    assert_eq!(m.uii().unwrap().as_str(), "D1HLD9ABCDE000001");
    let unused: Vec<_> = m.unused().iter().map(|e| e.qualifier.as_str()).collect();
    assert_eq!(unused, ["16D"]);
}

#[test]
fn never_panics_on_junk() {
    let junk = [
        "",
        "[)>",
        "[)><RS>",
        "[)><RS><EOT>",
        "[)><RS>06",
        "[)><RS>06<GS>",
        "[)><RS>06<GS>V",
        "[)><RS>06<GS>1234V1",
        "[)><RS>12<GS> ",
        "[)><RS>05<GS>",
        "[)><RS>06<RS>12<RS><EOT>",
        "[)><RS>06<GS>17VÄÖÜ12<GS>Sé<RS><EOT>",
        "[)><RS>06<GS>18V<GS>S1<RS><EOT>",
    ];
    for j in junk {
        let _ = Mark::parse(j).and_then(|m| m.uii());
    }
}

#[test]
fn format_follows_the_agency() {
    let g = Uii::giai("095201234ABC123").unwrap();
    assert_eq!(g.iac(), Iac::Gs1);
    assert_eq!(
        visible(&g.to_message(Format::DataIdentifiers)),
        "[)><RS>05<GS>8004095201234ABC123<RS><EOT>"
    );
    let c = Uii::construct1(Enterprise::cage("1HLD9").unwrap(), "1").unwrap();
    assert_eq!(
        visible(&c.to_message(Format::Gs1)),
        "[)><RS>06<GS>25SD1HLD91<RS><EOT>"
    );
    assert_eq!(
        Uii::from_concatenated("UN1234567891").unwrap().iac(),
        Iac::Duns
    );
}
