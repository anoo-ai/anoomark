// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-uii
//!
//! Unique Item Identifiers (UII) for MIL-STD-130 item marking in Rust:
//! build a UII from its parts, write the ISO/IEC 15434 message that goes
//! into the Data Matrix mark, and read a scanned mark back to its UII.
//!
//! ```
//! use anoomark_uii::{Enterprise, Format, Mark, Uii};
//!
//! // Construct 2: CAGE code, original part number, serial number.
//! let uii = Uii::construct2(Enterprise::cage("1HLD9")?, "ABCDE", "000001")?;
//! assert_eq!(uii.as_str(), "D1HLD9ABCDE000001");
//!
//! // The message for the Data Matrix symbol (RS, GS and EOT shown as text).
//! assert_eq!(
//!     anoomark_uii::visible(&uii.to_message(Format::DataIdentifiers)),
//!     "[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>"
//! );
//!
//! // A scanned mark back to its UII.
//! let mark = Mark::parse("[)><RS>12<GS>MFR 1HLD9<GS>PNO ABCDE<GS>SEQ 000001<RS><EOT>")?;
//! assert_eq!(mark.uii()?.as_str(), "D1HLD9ABCDE000001");
//! # Ok::<(), anoomark_uii::Error>(())
//! ```
//!
//! Rules come from the public text of MIL-STD-130N and the ISO/IEC 15434
//! message structure it requires. No vendor software was inspected.
//!
//! Scope of this preview: issuing agencies CAGE/NCAGE (`D`), DUNS (`UN`)
//! and DoDAAC (`LD`); Data Identifiers 17V, 12V, 18V, 1P, S, 18S and 25S
//! (format 06); text element identifiers MFR, CAG, DUN, PNO, SER, SEQ and
//! UID (format 12, and the older DD); GS1 GIAI, AI (8004) (format 05).
//! Anything else in a mark is kept and reported, never silently used.

use std::fmt;

/// ISO/IEC 15434 record separator.
pub const RS: char = '\u{1e}';
/// ISO/IEC 15434 group separator.
pub const GS: char = '\u{1d}';
/// ISO/IEC 15434 end of transmission.
pub const EOT: char = '\u{04}';

/// Message header of ISO/IEC 15434.
const HEADER: &str = "[)>";

/// Longest UII allowed by MIL-STD-130, issuing agency code included.
pub const MAX_LEN: usize = 50;

/// Errors from building or reading a UII.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A value that is empty.
    #[error("{0} is empty")]
    Empty(&'static str),
    /// A character outside A to Z, 0 to 9, `-` and `/`.
    #[error("{what} {value:?} may only contain A-Z, 0-9, '-' and '/'")]
    Charset {
        /// Which part of the UII.
        what: &'static str,
        /// The offending value.
        value: String,
    },
    /// An enterprise identifier of the wrong form.
    #[error("{kind} {value:?} must be {expected}")]
    Enterprise {
        /// CAGE, DUNS or DoDAAC.
        kind: &'static str,
        /// The offending value.
        value: String,
        /// What it should look like.
        expected: &'static str,
    },
    /// A UII longer than 50 characters.
    #[error("UII {0:?} is {len} characters long; MIL-STD-130 allows at most 50", len = .0.len())]
    TooLong(String),
    /// An issuing agency code this crate does not handle.
    #[error("issuing agency code of {0:?} is not supported (supported: D, UN, LD, GS1)")]
    UnknownIac(String),
    /// Not a well-formed ISO/IEC 15434 message.
    #[error("not an ISO/IEC 15434 message: {0}")]
    Envelope(String),
    /// The mark does not hold enough data to form a UII.
    #[error("cannot derive a UII: {0}")]
    Incomplete(String),
    /// The mark holds conflicting data.
    #[error("ambiguous mark: {0}")]
    Ambiguous(String),
    /// GS1 data that is not valid.
    #[error("GS1 data: {0}")]
    Gs1(#[from] anoomark_gs1::Error),
}

/// Result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// The agency that issued the enterprise identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Iac {
    /// CAGE or NCAGE code, issuing agency code `D`.
    Cage,
    /// DUNS number, issuing agency code `UN`.
    Duns,
    /// DoD Activity Address Code, issuing agency code `LD`.
    Dodaac,
    /// GS1 company prefix; the UII starts with the prefix itself (IAC `0`-`9`).
    Gs1,
}

impl Iac {
    /// The issuing agency code written at the start of the UII.
    pub fn code(self) -> &'static str {
        match self {
            Iac::Cage => "D",
            Iac::Duns => "UN",
            Iac::Dodaac => "LD",
            Iac::Gs1 => "",
        }
    }
}

/// An enterprise identifier with its issuing agency.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Enterprise {
    iac: Iac,
    id: String,
}

impl Enterprise {
    /// A CAGE or NCAGE code: five characters, A-Z and 0-9.
    pub fn cage(code: &str) -> Result<Self> {
        if code.len() != 5
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(Error::Enterprise {
                kind: "CAGE code",
                value: code.into(),
                expected: "5 characters, A-Z and 0-9",
            });
        }
        Ok(Self {
            iac: Iac::Cage,
            id: code.into(),
        })
    }

    /// A DUNS number: nine digits.
    pub fn duns(number: &str) -> Result<Self> {
        if number.len() != 9 || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Enterprise {
                kind: "DUNS number",
                value: number.into(),
                expected: "9 digits",
            });
        }
        Ok(Self {
            iac: Iac::Duns,
            id: number.into(),
        })
    }

    /// A DoDAAC: six characters, A-Z and 0-9.
    pub fn dodaac(code: &str) -> Result<Self> {
        if code.len() != 6
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(Error::Enterprise {
                kind: "DoDAAC",
                value: code.into(),
                expected: "6 characters, A-Z and 0-9",
            });
        }
        Ok(Self {
            iac: Iac::Dodaac,
            id: code.into(),
        })
    }

    /// An identifier that starts with its issuing agency code, as in
    /// Data Identifier 18V: `D1HLD9`, `UN123456789` or `LDX09H1A`.
    pub fn with_iac(value: &str) -> Result<Self> {
        if let Some(rest) = value.strip_prefix("UN") {
            Self::duns(rest)
        } else if let Some(rest) = value.strip_prefix("LD") {
            Self::dodaac(rest)
        } else if let Some(rest) = value.strip_prefix('D') {
            Self::cage(rest)
        } else {
            Err(Error::UnknownIac(value.into()))
        }
    }

    /// The issuing agency.
    pub fn iac(&self) -> Iac {
        self.iac
    }

    /// The identifier without its issuing agency code.
    pub fn id(&self) -> &str {
        &self.id
    }

    fn prefixed(&self) -> String {
        format!("{}{}", self.iac.code(), self.id)
    }
}

/// How the serial number is made unique (MIL-STD-130 UII constructs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Construct {
    /// Construct #1: serial number unique within the enterprise.
    One,
    /// Construct #2: serial number unique within the original part,
    /// lot or batch number.
    Two,
}

/// A Unique Item Identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Uii {
    value: String,
    iac: Iac,
    construct: Option<Construct>,
    enterprise: Option<Enterprise>,
    part: Option<String>,
    serial: Option<String>,
}

fn check_chars(what: &'static str, value: &str) -> Result<()> {
    if value.is_empty() {
        return Err(Error::Empty(what));
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'/')
    {
        return Err(Error::Charset {
            what,
            value: value.into(),
        });
    }
    Ok(())
}

fn check_len(value: String) -> Result<String> {
    if value.len() > MAX_LEN {
        Err(Error::TooLong(value))
    } else {
        Ok(value)
    }
}

impl Uii {
    /// Construct #1: issuing agency code, enterprise identifier, and a
    /// serial number unique within the enterprise.
    pub fn construct1(enterprise: Enterprise, serial: &str) -> Result<Self> {
        check_chars("serial number", serial)?;
        Ok(Self {
            value: check_len(format!("{}{serial}", enterprise.prefixed()))?,
            iac: enterprise.iac,
            construct: Some(Construct::One),
            enterprise: Some(enterprise),
            part: None,
            serial: Some(serial.into()),
        })
    }

    /// Construct #2: issuing agency code, enterprise identifier, original
    /// part (or lot or batch) number, and a serial number unique within it.
    pub fn construct2(enterprise: Enterprise, part: &str, serial: &str) -> Result<Self> {
        check_chars("part number", part)?;
        check_chars("serial number", serial)?;
        Ok(Self {
            value: check_len(format!("{}{part}{serial}", enterprise.prefixed()))?,
            iac: enterprise.iac,
            construct: Some(Construct::Two),
            enterprise: Some(enterprise),
            part: Some(part.into()),
            serial: Some(serial.into()),
        })
    }

    /// A complete UII given as one value, such as Data Identifier 25S or
    /// text element UID. It must start with a supported issuing agency
    /// code; its parts are not known.
    pub fn from_concatenated(value: &str) -> Result<Self> {
        check_chars("UII", value)?;
        let iac = if value.starts_with("UN") {
            Iac::Duns
        } else if value.starts_with("LD") {
            Iac::Dodaac
        } else if value.starts_with('D') {
            Iac::Cage
        } else {
            return Err(Error::UnknownIac(value.into()));
        };
        Ok(Self {
            value: check_len(value.into())?,
            iac,
            construct: None,
            enterprise: None,
            part: None,
            serial: None,
        })
    }

    /// A GS1 Global Individual Asset Identifier, AI (8004), which DoD
    /// accepts as an IUID equivalent. The UII is the GIAI itself.
    pub fn giai(giai: &str) -> Result<Self> {
        anoomark_gs1::Message::parse(&format!("(8004){giai}"))?;
        Ok(Self {
            value: check_len(giai.into())?,
            iac: Iac::Gs1,
            construct: None,
            enterprise: None,
            part: None,
            serial: None,
        })
    }

    /// The UII as one string, issuing agency code first.
    pub fn as_str(&self) -> &str {
        &self.value
    }

    /// The issuing agency, read from the start of the UII.
    pub fn iac(&self) -> Iac {
        self.iac
    }

    /// The construct, when the UII was built from its parts.
    pub fn construct(&self) -> Option<Construct> {
        self.construct
    }

    /// The enterprise, when known.
    pub fn enterprise(&self) -> Option<&Enterprise> {
        self.enterprise.as_ref()
    }

    /// The original part, lot or batch number (construct #2).
    pub fn part(&self) -> Option<&str> {
        self.part.as_deref()
    }

    /// The serial number, when known.
    pub fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    /// A GIAI is always written with GS1 semantics (format 05), and a
    /// UII of another agency never is (format 06 is used instead).
    fn effective(&self, format: Format) -> Format {
        match (self.iac, format) {
            (Iac::Gs1, _) => Format::Gs1,
            (_, Format::Gs1) => Format::DataIdentifiers,
            (_, f) => f,
        }
    }

    /// The data elements to mark, each as (qualifier, value). A GIAI is
    /// always written with GS1 semantics and a UII of another agency
    /// never is; the format is adjusted to match.
    pub fn elements(&self, format: Format) -> Vec<(String, String)> {
        let e = |q: &str, v: &str| (q.to_string(), v.to_string());
        match (self.effective(format), &self.enterprise, self.construct) {
            (Format::Gs1, _, _) => vec![e("8004", &self.value)],
            (Format::DataIdentifiers, Some(ent), Some(Construct::Two)) => vec![
                di_for(ent),
                e("1P", self.part.as_deref().unwrap_or_default()),
                e("S", self.serial.as_deref().unwrap_or_default()),
            ],
            (Format::TextElements, Some(ent), Some(Construct::Two)) if ent.iac != Iac::Dodaac => {
                vec![
                    e(tei_for(ent), &ent.id),
                    e("PNO", self.part.as_deref().unwrap_or_default()),
                    e("SER", self.serial.as_deref().unwrap_or_default()),
                ]
            }
            // Construct #1, DoDAAC or a UII known only as a whole: one
            // element that carries the complete UII, so no reader has to
            // guess the construct.
            (Format::DataIdentifiers, _, _) => vec![e("25S", &self.value)],
            (Format::TextElements, _, _) => vec![e("UID", &self.value)],
        }
    }

    /// The ISO/IEC 15434 message for the Data Matrix mark, with real RS,
    /// GS and EOT characters (format adjusted as for [`Uii::elements`]).
    /// See [`visible`] to print it.
    pub fn to_message(&self, format: Format) -> String {
        let format = self.effective(format);
        let fmt = match format {
            Format::Gs1 => "05",
            Format::DataIdentifiers => "06",
            Format::TextElements => "12",
        };
        let mut out = format!("{HEADER}{RS}{fmt}");
        for (q, v) in self.elements(format) {
            out.push(GS);
            out.push_str(&q);
            if format == Format::TextElements {
                out.push(' ');
            }
            out.push_str(&v);
        }
        out.push(RS);
        out.push(EOT);
        out
    }

    /// A ZPL Data Matrix field (`^BX`, quality 200) for this UII at the
    /// current field origin, with the separators written as `_dNNN`
    /// escapes. `module` is the module size in dots.
    pub fn to_zpl(&self, format: Format, module: u8) -> String {
        let mut data = String::new();
        for c in self.to_message(format).chars() {
            match c {
                '_' => data.push_str("__"),
                c if c.is_ascii_control() => data.push_str(&format!("_d{:03}", c as u32)),
                c => data.push(c),
            }
        }
        format!("^BXN,{module},200,,,,_^FD{data}^FS")
    }
}

fn di_for(ent: &Enterprise) -> (String, String) {
    match ent.iac {
        Iac::Cage => ("17V".into(), ent.id.clone()),
        Iac::Duns => ("12V".into(), ent.id.clone()),
        // 18V carries the issuing agency code in its value.
        Iac::Dodaac | Iac::Gs1 => ("18V".into(), ent.prefixed()),
    }
}

fn tei_for(ent: &Enterprise) -> &'static str {
    match ent.iac {
        Iac::Duns => "DUN",
        _ => "MFR",
    }
}

impl fmt::Display for Uii {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value)
    }
}

/// Which semantics the mark uses (the ISO/IEC 15434 format indicator).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// Format 05: GS1 Application Identifiers.
    Gs1,
    /// Format 06: ANSI MH10.8.2 Data Identifiers.
    DataIdentifiers,
    /// Format 12: ATA text element identifiers (also read from the older
    /// DoD format indicator DD).
    TextElements,
}

/// One data element of a mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// The qualifier: a Data Identifier (`17V`), a text element
    /// identifier (`MFR`) or a GS1 AI (`8004`).
    pub qualifier: String,
    /// The value.
    pub value: String,
}

/// A parsed ISO/IEC 15434 mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    format: Format,
    elements: Vec<Element>,
}

/// Show RS, GS and EOT as `<RS>`, `<GS>` and `<EOT>`.
pub fn visible(message: &str) -> String {
    message
        .replace(RS, "<RS>")
        .replace(GS, "<GS>")
        .replace(EOT, "<EOT>")
}

/// Turn `<RS>`, `<GS>` and `<EOT>` (any case) back into the characters.
fn unvisible(input: &str) -> String {
    let mut s = input.to_string();
    for (name, c) in [("RS", RS), ("GS", GS), ("EOT", EOT)] {
        for form in [format!("<{name}>"), format!("<{}>", name.to_lowercase())] {
            s = s.replace(&form, &c.to_string());
        }
    }
    s
}

fn split_di(field: &str) -> Option<(String, String)> {
    let digits = field.bytes().take_while(u8::is_ascii_digit).count();
    let letter = field.as_bytes().get(digits)?;
    if digits > 3 || !letter.is_ascii_uppercase() {
        return None;
    }
    Some((field[..=digits].into(), field[digits + 1..].into()))
}

impl Mark {
    /// Parse an ISO/IEC 15434 message (`[)>` RS format GS ... RS EOT). The
    /// separators may be real characters or written as `<RS>`, `<GS>` and
    /// `<EOT>`. The trailing EOT may be missing, as some scanners drop it.
    pub fn parse(input: &str) -> Result<Self> {
        let s = unvisible(input.trim_end_matches(['\r', '\n']));
        let body = s
            .strip_prefix(HEADER)
            .and_then(|r| r.strip_prefix(RS))
            .ok_or_else(|| Error::Envelope("missing the [)> RS header".into()))?;
        let body = body.strip_suffix(EOT).unwrap_or(body);
        let mut records = body.split(RS).filter(|r| !r.is_empty());
        let record = records
            .next()
            .ok_or_else(|| Error::Envelope("no format record".into()))?;
        if records.next().is_some() {
            return Err(Error::Envelope(
                "more than one format record; read them separately".into(),
            ));
        }
        let (fmt, data) = record.split_once(GS).unwrap_or((record, ""));
        let format = match fmt {
            "05" => Format::Gs1,
            "06" => Format::DataIdentifiers,
            "12" | "DD" => Format::TextElements,
            other => {
                return Err(Error::Envelope(format!(
                    "format {other:?} is not supported (05, 06, 12, DD)"
                )))
            }
        };
        let mut elements = Vec::new();
        match format {
            Format::Gs1 => {
                let m = anoomark_gs1::Message::parse(data)?;
                for e in m.elements() {
                    elements.push(Element {
                        qualifier: e.ai.clone(),
                        value: e.value.clone(),
                    });
                }
            }
            Format::DataIdentifiers => {
                for field in data.split(GS).filter(|f| !f.is_empty()) {
                    let (q, v) = split_di(field).ok_or_else(|| {
                        Error::Envelope(format!("{field:?} does not start with a Data Identifier"))
                    })?;
                    elements.push(Element {
                        qualifier: q,
                        value: v,
                    });
                }
            }
            Format::TextElements => {
                for field in data.split(GS).filter(|f| !f.is_empty()) {
                    let (q, v) = field.split_once(' ').ok_or_else(|| {
                        Error::Envelope(format!(
                            "{field:?} is not a text element (TEI, space, value)"
                        ))
                    })?;
                    elements.push(Element {
                        qualifier: q.into(),
                        value: v.into(),
                    });
                }
            }
        }
        Ok(Self { format, elements })
    }

    /// The format of the mark.
    pub fn format(&self) -> Format {
        self.format
    }

    /// All data elements, in mark order.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    fn get(&self, quals: &[&str]) -> Result<Option<&str>> {
        let mut found: Option<&str> = None;
        for e in self
            .elements
            .iter()
            .filter(|e| quals.contains(&e.qualifier.as_str()))
        {
            match found {
                Some(v) if v != e.value => {
                    return Err(Error::Ambiguous(format!(
                        "{} appears with different values",
                        quals.join("/")
                    )))
                }
                _ => found = Some(&e.value),
            }
        }
        Ok(found)
    }

    /// Elements that this crate does not use to form a UII.
    pub fn unused(&self) -> Vec<&Element> {
        let used: &[&str] = match self.format {
            Format::Gs1 => &["8004"],
            Format::DataIdentifiers => &["17V", "12V", "18V", "1P", "S", "18S", "25S"],
            Format::TextElements => &["MFR", "CAG", "DUN", "PNO", "SER", "SEQ", "UID"],
        };
        self.elements
            .iter()
            .filter(|e| !used.contains(&e.qualifier.as_str()))
            .collect()
    }

    /// Derive the UII from the mark.
    pub fn uii(&self) -> Result<Uii> {
        match self.format {
            Format::Gs1 => match self.get(&["8004"])? {
                Some(giai) => Uii::giai(giai),
                None => Err(Error::Incomplete(
                    "no GIAI, AI (8004); other GS1 keys are not DoD UIIs here".into(),
                )),
            },
            Format::DataIdentifiers => {
                if let Some(v) = self.get(&["25S"])? {
                    return Uii::from_concatenated(v);
                }
                if let Some(v) = self.get(&["18S"])? {
                    // 18S: CAGE code followed by the serial number.
                    return Uii::from_concatenated(&format!("D{v}"));
                }
                let mut ents = Vec::new();
                if let Some(v) = self.get(&["17V"])? {
                    ents.push(Enterprise::cage(v)?);
                }
                if let Some(v) = self.get(&["12V"])? {
                    ents.push(Enterprise::duns(v)?);
                }
                if let Some(v) = self.get(&["18V"])? {
                    ents.push(Enterprise::with_iac(v)?);
                }
                self.build(
                    ents,
                    self.get(&["1P"])?,
                    self.get(&["S"])?,
                    "17V, 12V or 18V",
                    "S",
                )
            }
            Format::TextElements => {
                if let Some(v) = self.get(&["UID"])? {
                    return Uii::from_concatenated(v);
                }
                let mut ents = Vec::new();
                if let Some(v) = self.get(&["MFR", "CAG"])? {
                    ents.push(Enterprise::cage(v)?);
                }
                if let Some(v) = self.get(&["DUN"])? {
                    ents.push(Enterprise::duns(v)?);
                }
                self.build(
                    ents,
                    self.get(&["PNO"])?,
                    self.get(&["SER", "SEQ"])?,
                    "MFR, CAG or DUN",
                    "SER or SEQ",
                )
            }
        }
    }

    fn build(
        &self,
        mut ents: Vec<Enterprise>,
        part: Option<&str>,
        serial: Option<&str>,
        ent_names: &str,
        serial_names: &str,
    ) -> Result<Uii> {
        if ents.len() > 1 {
            return Err(Error::Ambiguous(
                "more than one enterprise identifier and no single-element UII (25S, 18S or UID)"
                    .into(),
            ));
        }
        let ent = ents
            .pop()
            .ok_or_else(|| Error::Incomplete(format!("no enterprise identifier ({ent_names})")))?;
        let serial = serial
            .ok_or_else(|| Error::Incomplete(format!("no serial number ({serial_names})")))?;
        match part {
            Some(p) => Uii::construct2(ent, p, serial),
            None => Uii::construct1(ent, serial),
        }
    }
}
