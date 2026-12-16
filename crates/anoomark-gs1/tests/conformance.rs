// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Conformance tests against the examples published in the GS1 Digital Link
//! URI Syntax standard, release 1.7.0 (August 2026), section 5:
//! <https://ref.gs1.org/standards/digital-link/uri-syntax/>

use anoomark_gs1::{Error, Message, GS};

/// (element string, URI on id.gs1.org, other published URIs for the same data)
const PUBLISHED: &[(&str, &str, &[&str])] = &[
    (
        "(01)09520123456788",
        "https://id.gs1.org/01/09520123456788",
        &[
            "https://brand.example.com/01/09520123456788",
            "https://brand.example.com/some-extra/pathinfo/01/09520123456788",
        ],
    ),
    (
        "(01)09520123456788(22)2A",
        "https://id.gs1.org/01/09520123456788/22/2A",
        &[
            "https://brand.example.com/01/09520123456788/22/2A",
            "https://retailer.example.com/01/09520123456788/22/2A",
        ],
    ),
    (
        "(01)09520123456788(10)ABC123",
        "https://id.gs1.org/01/09520123456788/10/ABC123",
        &[
            "https://brand.example.com/01/09520123456788/10/ABC123",
            "https://retailer.example.com/01/09520123456788/10/ABC123",
        ],
    ),
    (
        "(01)09520123456788(21)12345",
        "https://id.gs1.org/01/09520123456788/21/12345",
        &[
            "https://brand.example.com/01/09520123456788/21/12345",
            "https://retailer.example.com/01/09520123456788/21/12345",
        ],
    ),
    (
        "(01)09520123456788(17)180426(10)ABC1(21)12345",
        "https://id.gs1.org/01/09520123456788/10/ABC1/21/12345?17=180426",
        &["https://example.com/01/09520123456788/10/ABC1/21/12345?17=180426"],
    ),
    (
        "(01)09520123456788(3103)000195",
        "https://id.gs1.org/01/09520123456788?3103=000195",
        &["https://example.com/01/09520123456788?3103=000195"],
    ),
    (
        "(01)09520123456788(3103)000195(3922)0299(17)201225",
        "https://id.gs1.org/01/09520123456788?3103=000195&3922=0299&17=201225",
        &["https://example.com/01/09520123456788?3103=000195&3922=0299&17=201225"],
    ),
];

fn sorted(m: &Message) -> Vec<(String, String)> {
    let mut v: Vec<_> = m
        .elements()
        .iter()
        .map(|e| (e.ai.clone(), e.value.clone()))
        .collect();
    v.sort();
    v
}

#[test]
fn element_string_to_published_uri() {
    for (es, uri, _) in PUBLISHED {
        let m = Message::parse(es).unwrap_or_else(|e| panic!("{es}: {e}"));
        assert_eq!(
            m.to_digital_link("https://id.gs1.org").unwrap(),
            *uri,
            "{es}"
        );
    }
}

#[test]
fn published_uris_parse_to_the_element_string() {
    for (es, uri, others) in PUBLISHED {
        let want = sorted(&Message::parse(es).unwrap());
        for u in std::iter::once(uri).chain(others.iter()) {
            let m = Message::parse_digital_link(u).unwrap_or_else(|e| panic!("{u}: {e}"));
            assert_eq!(sorted(&m), want, "{u}");
        }
    }
}

#[test]
fn custom_domain_with_path_prefix() {
    let m = Message::parse("(01)09520123456788(21)12345").unwrap();
    assert_eq!(
        m.to_digital_link("https://brand.example.com/some-extra/pathinfo/")
            .unwrap(),
        "https://brand.example.com/some-extra/pathinfo/01/09520123456788/21/12345"
    );
}

#[test]
fn short_gtins_are_padded_to_14_digits() {
    let m = Message::parse_digital_link("https://id.gs1.org/01/9520123456788").unwrap();
    assert_eq!(m.get("01"), Some("09520123456788"));
}

#[test]
fn qualifiers_out_of_order_are_rejected() {
    let e = Message::parse_digital_link("https://id.gs1.org/01/09520123456788/21/12345/10/ABC1")
        .unwrap_err();
    assert!(matches!(e, Error::DigitalLink(_)), "{e}");
}

#[test]
fn qualifiers_are_put_in_standard_order() {
    let m = Message::parse("(01)09520123456788(21)12345(10)ABC1(22)2A").unwrap();
    assert_eq!(
        m.to_digital_link("https://id.gs1.org").unwrap(),
        "https://id.gs1.org/01/09520123456788/22/2A/10/ABC1/21/12345"
    );
}

#[test]
fn reserved_characters_are_percent_encoded() {
    let m = Message::parse("(01)09520123456788(21)A/B&C%D").unwrap();
    let uri = m.to_digital_link("https://id.gs1.org").unwrap();
    assert_eq!(uri, "https://id.gs1.org/01/09520123456788/21/A%2FB%26C%25D");
    assert_eq!(Message::parse_digital_link(&uri).unwrap(), m);
}

#[test]
fn non_ai_query_parameters_are_ignored_and_last_value_wins() {
    let m = Message::parse_digital_link(
        "https://id.gs1.org/01/09520123456788?linkType=gs1:pip&17=201224&17=201225",
    )
    .unwrap();
    assert_eq!(m.get("17"), Some("201225"));
    assert_eq!(m.elements().len(), 2);
}

#[test]
fn sscc_key() {
    let m = Message::parse("(00)006141411234567890").unwrap();
    assert_eq!(
        m.to_digital_link("https://id.gs1.org").unwrap(),
        "https://id.gs1.org/00/006141411234567890"
    );
}

#[test]
fn validation_errors() {
    let bad = |s: &str| Message::parse(s).unwrap_err();
    assert!(matches!(
        bad("(01)09520123456787"),
        Error::CheckDigit { expected: '8', .. }
    ));
    assert!(matches!(bad("(01)0952012345678"), Error::Length { .. }));
    assert!(matches!(
        bad("(01)09520123456788(21)123456789012345678901"),
        Error::Length { .. }
    ));
    assert!(matches!(
        bad("(01)09520123456788(21)ABC£"),
        Error::Charset { .. }
    ));
    assert!(matches!(
        bad("(01)09520123456788(17)181332"),
        Error::Content { .. }
    ));
    assert!(matches!(
        bad("(01)09520123456788(17)190229"),
        Error::Content { .. }
    ));
    assert!(Message::parse("(01)09520123456788(17)200229").is_ok());
    assert!(Message::parse("(01)09520123456788(17)200200").is_ok());
    assert!(matches!(bad("(06)X"), Error::UnknownAi(_)));
    assert!(matches!(bad("(21)12345"), Error::Requires { .. }));
    assert!(matches!(
        bad("(01)09520123456788(37)10"),
        Error::Excludes(..)
    ));
    assert!(matches!(
        bad("(01)09520123456788(01)09506000134352"),
        Error::Duplicate(_)
    ));
    assert!(matches!(bad(""), Error::Empty | Error::Syntax(_)));
    // Found by fuzzing: non-ASCII bytes inside fixed-length barcode data.
    assert!(matches!(bad("0109520123456é88"), Error::Syntax(_)));
}

#[test]
fn parentheses_in_values_are_escaped_in_bracketed_form() {
    // Found by fuzzing: an AI value that looks like another AI.
    let m = Message::from_pairs([("01", "09520123456788"), ("10", "A(21)B")]).unwrap();
    assert_eq!(m.to_bracketed(), "(01)09520123456788(10)A\\(21)B");
    assert_eq!(Message::parse(&m.to_bracketed()).unwrap(), m);
}

#[test]
fn query_cannot_carry_key_qualifiers() {
    let e =
        Message::parse_digital_link("https://id.gs1.org/01/09520123456788?21=12345").unwrap_err();
    assert!(matches!(e, Error::DigitalLink(_)), "{e}");
}

#[test]
fn barcode_data_puts_fixed_length_first_and_separates_variable_fields() {
    let m = Message::parse("(01)09520123456788(10)ABC1(21)12345(17)180426").unwrap();
    assert_eq!(
        m.to_barcode_data(),
        format!("01095201234567881718042610ABC1{GS}2112345")
    );
    let back = Message::parse(&format!("]d2{}", m.to_barcode_data())).unwrap();
    assert_eq!(sorted(&back), sorted(&m));
}

#[test]
fn unchecked_reports_linters_not_implemented() {
    let m = Message::parse("(01)09520123456788(21)12345").unwrap();
    assert!(m.unchecked().is_empty());
    let m = Message::parse("(01)09520123456788(422)528").unwrap();
    assert!(m
        .unchecked()
        .iter()
        .any(|(ai, l)| ai == "422" && l.starts_with("iso3166")));
}

/// Random and malformed input must return an error, never panic.
#[test]
fn never_panics_on_garbage() {
    let alphabet: Vec<char> = "0123456789()/?&=%#:.ABCxyz \u{1d}]d2httpsé日\\"
        .chars()
        .collect();
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..20_000 {
        let len = (seed % 40) as usize;
        let s: String = (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                alphabet[(seed % alphabet.len() as u64) as usize]
            })
            .collect();
        let _ = Message::parse(&s);
        let _ = Message::parse_digital_link(&format!("https://a/{s}"));
        let _ = Message::parse(&format!("(01){s}"));
    }
}
