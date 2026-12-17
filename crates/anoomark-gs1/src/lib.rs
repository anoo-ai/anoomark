// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-gs1
//!
//! GS1 identifiers, element strings and GS1 Digital Link URIs in Rust:
//! build, parse and validate the data that goes into GS1 barcodes and
//! 2D codes (GS1 DataMatrix, GS1 QR Code, GS1-128).
//!
//! ```
//! use anoomark_gs1::Message;
//!
//! let m = Message::parse("(01)09520123456788(17)180426(10)ABC1(21)12345")?;
//! assert_eq!(
//!     m.to_digital_link("https://id.gs1.org")?,
//!     "https://id.gs1.org/01/09520123456788/10/ABC1/21/12345?17=180426"
//! );
//!
//! let back = Message::parse_digital_link("https://id.gs1.org/01/09520123456788/21/12345")?;
//! assert_eq!(back.to_bracketed(), "(01)09520123456788(21)12345");
//! # Ok::<(), anoomark_gs1::Error>(())
//! ```
//!
//! AI definitions come from the GS1 Barcode Syntax Dictionary (Apache-2.0,
//! shipped unmodified); Digital Link rules from the GS1 Digital Link URI
//! Syntax standard. No vendor software was inspected.
//!
//! Content checks: lengths, character sets, the GS1 check digit (`csum`),
//! dates (`yymmdd`, `yymmd0`), `zero`, `nonzero` and the dictionary's
//! required and excluded AI pairings are enforced. Other content checks
//! named in the dictionary (for example country codes or `csumalpha`) are not
//! implemented yet and are listed by [`Message::unchecked`].

mod dict;

pub use dict::{all as all_ais, lookup, AiInfo, Charset, Component};

/// The ASCII group separator used as FNC1 between variable-length fields.
pub const GS: char = '\u{1d}';

/// Errors from parsing or validating GS1 data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The input holds no AI data.
    #[error("no GS1 Application Identifier data")]
    Empty,
    /// Not a known Application Identifier.
    #[error("unknown Application Identifier at {0:?}")]
    UnknownAi(String),
    /// Bracketed input that is not well formed.
    #[error("malformed element string: {0}")]
    Syntax(String),
    /// A value of the wrong length.
    #[error("AI ({ai}): value {value:?} must be {expected} characters long")]
    Length {
        /// The AI.
        ai: String,
        /// The offending value.
        value: String,
        /// Allowed length.
        expected: String,
    },
    /// A value with characters outside the AI's character set.
    #[error("AI ({ai}): {value:?} may only contain {charset}")]
    Charset {
        /// The AI.
        ai: String,
        /// The offending value.
        value: String,
        /// Allowed characters.
        charset: String,
    },
    /// A wrong GS1 check digit.
    #[error("AI ({ai}): check digit of {value} should be {expected}")]
    CheckDigit {
        /// The AI.
        ai: String,
        /// The offending value.
        value: String,
        /// The correct check digit.
        expected: char,
    },
    /// A content check failed (date, zero, ...).
    #[error("AI ({ai}): {value:?} {problem}")]
    Content {
        /// The AI.
        ai: String,
        /// The offending value.
        value: String,
        /// What is wrong.
        problem: &'static str,
    },
    /// An AI appears twice with different values.
    #[error("AI ({0}) appears more than once with different values")]
    Duplicate(String),
    /// A required companion AI is missing.
    #[error("AI ({ai}) requires {needs}")]
    Requires {
        /// The AI.
        ai: String,
        /// The missing combinations, e.g. `(01) or (02)`.
        needs: String,
    },
    /// Two AIs that may not be used together.
    #[error("AI ({0}) may not be used together with AI ({1})")]
    Excludes(String, String),
    /// Not a usable GS1 Digital Link URI.
    #[error("not a GS1 Digital Link URI: {0}")]
    DigitalLink(String),
}

/// Result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// GS1 modulo-10 check digit for the digits in `body` (the number without
/// its check digit). Used by GTIN, SSCC, GLN and other GS1 keys.
///
/// ```
/// assert_eq!(anoomark_gs1::check_digit("0952012345678"), Some('8'));
/// ```
pub fn check_digit(body: &str) -> Option<char> {
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = body
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 })
        .sum();
    char::from_digit((10 - sum % 10) % 10, 10)
}

/// Whether the last digit of `digits` is its correct GS1 check digit.
pub fn has_valid_check_digit(digits: &str) -> bool {
    digits.len() >= 2 && check_digit(&digits[..digits.len() - 1]) == digits.chars().last()
}

/// Bring a GTIN-8, GTIN-12 or GTIN-13 to the 14-digit form used in element
/// strings and Digital Link URIs. Other lengths are returned unchanged.
pub fn gtin14(gtin: &str) -> String {
    match gtin.len() {
        8 | 12 | 13 if gtin.bytes().all(|b| b.is_ascii_digit()) => format!("{gtin:0>14}"),
        _ => gtin.to_string(),
    }
}

/// One AI with its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Application Identifier, e.g. `"01"`.
    pub ai: String,
    /// The data field.
    pub value: String,
}

/// A validated set of GS1 element strings, in the order given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    elements: Vec<Element>,
}

impl Message {
    /// Build and validate a message from `(ai, value)` pairs.
    pub fn from_pairs<I, A, V>(pairs: I) -> Result<Message>
    where
        I: IntoIterator<Item = (A, V)>,
        A: Into<String>,
        V: Into<String>,
    {
        let elements = pairs
            .into_iter()
            .map(|(a, v)| Element {
                ai: a.into(),
                value: v.into(),
            })
            .collect();
        Message::new(elements)
    }

    fn new(elements: Vec<Element>) -> Result<Message> {
        let m = Message::new_unpaired(elements)?;
        m.check_pairings()?;
        Ok(m)
    }

    fn new_unpaired(elements: Vec<Element>) -> Result<Message> {
        if elements.is_empty() {
            return Err(Error::Empty);
        }
        let mut out: Vec<Element> = Vec::with_capacity(elements.len());
        for e in elements {
            let info = lookup(&e.ai).ok_or_else(|| Error::UnknownAi(e.ai.clone()))?;
            validate_value(info, &e.value)?;
            match out.iter().find(|x| x.ai == e.ai) {
                Some(x) if x.value == e.value => continue,
                Some(_) => return Err(Error::Duplicate(e.ai)),
                None => out.push(e),
            }
        }
        Ok(Message { elements: out })
    }

    /// Like [`Message::parse`], but without the AI pairing rules (for
    /// example "(37) requires (00) with (02)"). Use it for one symbol of a
    /// label whose symbols together carry the paired AIs, as on a GS1
    /// logistic label, and check the whole label with [`Message::parse`]
    /// or [`Message::combine`]. Check digits, formats and duplicates are
    /// still checked.
    pub fn parse_unpaired(input: &str) -> Result<Message> {
        let s = input.trim();
        let elements = if s.starts_with('(') {
            parse_bracketed(s)?
        } else if s.starts_with("http://") || s.starts_with("https://") {
            Message::parse_digital_link(s)?.elements
        } else {
            parse_unbracketed(s)?
        };
        Message::new_unpaired(elements)
    }

    /// The union of several messages (one per symbol on a label), with the
    /// pairing rules checked across all of them. An AI may appear in more
    /// than one message only with the same value.
    pub fn combine<'a>(messages: impl IntoIterator<Item = &'a Message>) -> Result<Message> {
        Message::new(
            messages
                .into_iter()
                .flat_map(|m| m.elements.iter().cloned())
                .collect(),
        )
    }

    /// Parse bracketed (`(01)09520123456788(21)12345`) or unbracketed
    /// element strings. Unbracketed data uses the ASCII group separator
    /// (0x1D) after variable-length fields and may start with a symbology
    /// identifier such as `]d2`, `]Q3` or `]C1`. A GS1 Digital Link URI
    /// (starting with `http://` or `https://`) is also accepted.
    pub fn parse(input: &str) -> Result<Message> {
        let s = input.trim();
        if s.starts_with("http://")
            || s.starts_with("https://")
            || s.starts_with("HTTP://")
            || s.starts_with("HTTPS://")
        {
            return Message::parse_digital_link(s);
        }
        if s.starts_with('(') {
            return Message::new(parse_bracketed(s)?);
        }
        Message::new(parse_unbracketed(s)?)
    }

    /// The elements, in order.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// The value of `ai`, if present.
    pub fn get(&self, ai: &str) -> Option<&str> {
        self.elements
            .iter()
            .find(|e| e.ai == ai)
            .map(|e| e.value.as_str())
    }

    /// Human-readable form: `(01)09520123456788(21)12345`. A `(` inside a
    /// value is written as `\(`, as the GS1 bracketed syntax requires, so
    /// the output always parses back to the same message.
    pub fn to_bracketed(&self) -> String {
        self.elements
            .iter()
            .map(|e| format!("({}){}", e.ai, e.value.replace('(', "\\(")))
            .collect()
    }

    /// Barcode data: AIs and values concatenated, pre-defined-length AIs
    /// first, with [`GS`] after every variable-length field except the
    /// last. The symbology's leading FNC1 is up to the barcode encoder.
    pub fn to_barcode_data(&self) -> String {
        let (fixed, var): (Vec<&Element>, Vec<&Element>) = self
            .elements
            .iter()
            .partition(|e| lookup(&e.ai).is_some_and(|i| i.predefined_length));
        let ordered: Vec<&Element> = fixed.into_iter().chain(var).collect();
        let mut out = String::new();
        for (i, e) in ordered.iter().enumerate() {
            out.push_str(&e.ai);
            out.push_str(&e.value);
            let predefined = lookup(&e.ai).is_some_and(|i| i.predefined_length);
            if !predefined && i + 1 < ordered.len() {
                out.push(GS);
            }
        }
        out
    }

    /// Content checks named by the dictionary for these AIs that this
    /// crate does not implement yet, as `(ai, check)` pairs.
    pub fn unchecked(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for e in &self.elements {
            if let Some(info) = lookup(&e.ai) {
                for c in &info.components {
                    for l in &c.linters {
                        if !IMPLEMENTED_LINTERS.contains(&l.as_str())
                            && !IGNORED_LINTERS.contains(&l.as_str())
                        {
                            out.push((e.ai.clone(), l.clone()));
                        }
                    }
                }
            }
        }
        out
    }

    /// GS1 Digital Link URI on `base` (for example `https://id.gs1.org` or
    /// a brand's own domain, optionally with a path prefix).
    ///
    /// The first primary key AI in the message goes in the path with its
    /// key qualifiers in the order the standard requires; every other AI
    /// becomes a query parameter, in message order.
    pub fn to_digital_link(&self, base: &str) -> Result<String> {
        let base = base.trim_end_matches('/');
        if !(base.starts_with("https://") || base.starts_with("http://")) {
            return Err(Error::DigitalLink(format!(
                "base {base:?} must start with https://"
            )));
        }
        let (ki, key, sequences) = self
            .elements
            .iter()
            .enumerate()
            .find_map(|(i, e)| {
                lookup(&e.ai)
                    .and_then(|info| info.dl_primary_key.as_ref())
                    .map(|q| (i, e, q))
            })
            .ok_or_else(|| {
                Error::DigitalLink("no primary key AI (such as (01) GTIN or (00) SSCC)".into())
            })?;

        let qualifier_ais: Vec<&str> = sequences.iter().flatten().map(String::as_str).collect();
        let present: Vec<&Element> = self
            .elements
            .iter()
            .filter(|e| qualifier_ais.contains(&e.ai.as_str()))
            .collect();
        let path_quals: Vec<&Element> = if present.is_empty() {
            Vec::new()
        } else {
            let seq = sequences
                .iter()
                .find(|seq| present.iter().all(|e| seq.contains(&e.ai)))
                .ok_or_else(|| {
                    Error::DigitalLink(format!(
                        "key qualifiers {} cannot be combined",
                        present
                            .iter()
                            .map(|e| format!("({})", e.ai))
                            .collect::<String>()
                    ))
                })?;
            seq.iter()
                .filter_map(|ai| present.iter().copied().find(|e| &e.ai == ai))
                .collect()
        };

        let mut uri = format!("{base}/{}/{}", key.ai, pct(&key.value));
        for q in &path_quals {
            uri.push_str(&format!("/{}/{}", q.ai, pct(&q.value)));
        }
        let mut sep = '?';
        for (i, e) in self.elements.iter().enumerate() {
            if i == ki || path_quals.iter().any(|q| q.ai == e.ai) {
                continue;
            }
            if !lookup(&e.ai).is_some_and(|info| info.dl_attribute) {
                return Err(Error::DigitalLink(format!(
                    "AI ({}) is neither a key qualifier of ({}) nor a Digital Link data attribute",
                    e.ai, key.ai
                )));
            }
            uri.push_str(&format!("{sep}{}={}", e.ai, pct(&e.value)));
            sep = '&';
        }
        Ok(uri)
    }

    /// Parse a GS1 Digital Link URI (uncompressed form). Any domain and
    /// path prefix is accepted; the GS1 path starts at the first primary
    /// key AI that is followed only by valid key qualifiers. Non-numeric
    /// query parameters (such as `linkType`) are ignored. GTIN-8/12/13 in
    /// the path are padded to 14 digits.
    pub fn parse_digital_link(uri: &str) -> Result<Message> {
        let err = |m: &str| Error::DigitalLink(m.to_string());
        let rest = ["https://", "http://", "HTTPS://", "HTTP://"]
            .iter()
            .find_map(|s| uri.strip_prefix(s))
            .ok_or_else(|| err("scheme must be http or https"))?;
        let rest = rest.split('#').next().unwrap_or_default();
        let (hier, query) = match rest.split_once('?') {
            Some((h, q)) => (h, q),
            None => (rest, ""),
        };
        let (domain, path) = hier.split_once('/').ok_or_else(|| err("no path"))?;
        if domain.is_empty() {
            return Err(err("no domain"));
        }
        let segs: Vec<&str> = path.split('/').collect();
        let mut path_elements = None;
        for start in 0..segs.len() {
            if let Some(found) = path_from(&segs[start..])? {
                path_elements = Some(found);
                break;
            }
        }
        let mut elements = path_elements.ok_or_else(|| err("no GS1 primary key in the path"))?;

        for pair in query.split(['&', ';']).filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if !k.bytes().all(|b| b.is_ascii_digit()) {
                continue; // linkType, context, etc.
            }
            let info = lookup(k).ok_or_else(|| Error::UnknownAi(k.to_string()))?;
            if !info.dl_attribute {
                return Err(Error::DigitalLink(format!(
                    "AI ({k}) is not allowed as a query parameter"
                )));
            }
            let v = unpct(v)?;
            if elements.iter().take(1).any(|e: &Element| e.ai == k) {
                return Err(Error::DigitalLink(format!(
                    "AI ({k}) is already the primary key"
                )));
            }
            // The standard says the last value wins for a repeated key.
            elements.retain(|e| e.ai != k);
            elements.push(Element {
                ai: k.to_string(),
                value: v,
            });
        }
        Message::new(elements)
    }

    fn check_pairings(&self) -> Result<()> {
        let has = |pat: &str| self.elements.iter().any(|e| matches_pattern(pat, &e.ai));
        for e in &self.elements {
            let Some(info) = lookup(&e.ai) else { continue };
            for group in &info.requires {
                if !group.iter().any(|alt| alt.iter().all(|p| has(p))) {
                    let needs = group
                        .iter()
                        .map(|alt| {
                            alt.iter()
                                .map(|p| format!("({p})"))
                                .collect::<Vec<_>>()
                                .join(" with ")
                        })
                        .collect::<Vec<_>>()
                        .join(" or ");
                    return Err(Error::Requires {
                        ai: e.ai.clone(),
                        needs,
                    });
                }
            }
            for pat in &info.excludes {
                if let Some(other) = self
                    .elements
                    .iter()
                    .find(|o| o.ai != e.ai && matches_pattern(pat, &o.ai))
                {
                    return Err(Error::Excludes(e.ai.clone(), other.ai.clone()));
                }
            }
        }
        Ok(())
    }
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_bracketed())
    }
}

impl std::str::FromStr for Message {
    type Err = Error;
    fn from_str(s: &str) -> Result<Message> {
        Message::parse(s)
    }
}

const IMPLEMENTED_LINTERS: &[&str] = &["csum", "yymmdd", "yymmd0", "zero", "nonzero"];
/// Checks that need data outside the message (company prefix lengths).
const IGNORED_LINTERS: &[&str] = &["gcppos1", "gcppos2"];

/// `pat` may use `n` for any digit, as in `310n` or `35nn`.
fn matches_pattern(pat: &str, ai: &str) -> bool {
    pat.len() == ai.len()
        && pat
            .bytes()
            .zip(ai.bytes())
            .all(|(p, a)| p == a || (p == b'n' && a.is_ascii_digit()))
}

fn validate_value(info: &AiInfo, value: &str) -> Result<()> {
    let ai = &info.ai;
    let len_err = || Error::Length {
        ai: ai.clone(),
        value: value.to_string(),
        expected: match info.fixed_length() {
            Some(n) => n.to_string(),
            None => format!("at most {}", info.max_length()),
        },
    };
    if !value.is_ascii() {
        return Err(Error::Charset {
            ai: ai.clone(),
            value: value.to_string(),
            charset: info.describe_charsets(),
        });
    }
    let mut rest = value;
    for (i, c) in info.components.iter().enumerate() {
        if rest.is_empty() && c.optional {
            break;
        }
        // Only the final component may vary in length.
        let take = if i + 1 == info.components.len() {
            rest.len()
        } else {
            c.max
        };
        if rest.len() < take || take < c.min || take > c.max {
            return Err(len_err());
        }
        let (part, tail) = rest.split_at(take);
        rest = tail;
        if !part.chars().all(|ch| c.charset.contains(ch)) {
            return Err(Error::Charset {
                ai: ai.clone(),
                value: value.to_string(),
                charset: info.describe_charsets(),
            });
        }
        for l in &c.linters {
            lint(ai, value, part, l)?;
        }
    }
    if !rest.is_empty() || value.is_empty() {
        return Err(len_err());
    }
    Ok(())
}

fn lint(ai: &str, value: &str, part: &str, linter: &str) -> Result<()> {
    let content = |problem| Error::Content {
        ai: ai.to_string(),
        value: value.to_string(),
        problem,
    };
    match linter {
        "csum" => {
            if !has_valid_check_digit(part) {
                return Err(Error::CheckDigit {
                    ai: ai.to_string(),
                    value: part.to_string(),
                    expected: check_digit(&part[..part.len().saturating_sub(1)]).unwrap_or('?'),
                });
            }
        }
        "yymmdd" | "yymmd0" => {
            let n = |r: std::ops::Range<usize>| part.get(r).and_then(|s| s.parse::<u32>().ok());
            let (Some(yy), Some(mm), Some(dd)) = (n(0..2), n(2..4), n(4..6)) else {
                return Err(content("is not a YYMMDD date"));
            };
            let year = 2000 + yy; // only leap years matter here; 2000-2099 covers the dictionary's window
            let days = match mm {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                2 if year % 4 == 0 => 29,
                2 => 28,
                _ => return Err(content("has an invalid month")),
            };
            let day_ok = dd <= days && (dd > 0 || linter == "yymmd0");
            if !day_ok {
                return Err(content("has an invalid day"));
            }
        }
        "zero" if part != "0" => return Err(content("must be 0")),
        "nonzero" if part.bytes().all(|b| b == b'0') => return Err(content("must not be zero")),
        _ => {}
    }
    Ok(())
}

fn parse_bracketed(s: &str) -> Result<Vec<Element>> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let inner = rest
            .strip_prefix('(')
            .ok_or_else(|| Error::Syntax(format!("expected '(' at {rest:?}")))?;
        let close = inner
            .find(')')
            .ok_or_else(|| Error::Syntax("missing ')'".into()))?;
        let ai = &inner[..close];
        if lookup(ai).is_none() {
            return Err(Error::UnknownAi(ai.to_string()));
        }
        let after = &inner[close + 1..];
        // The value runs to the next unescaped "(<known AI>)"; "\(" is a
        // literal parenthesis.
        let mut end = after.len();
        for (i, _) in after.match_indices('(') {
            if after[..i].ends_with('\\') {
                continue;
            }
            if let Some(c) = after[i + 1..].find(')') {
                if lookup(&after[i + 1..i + 1 + c]).is_some() {
                    end = i;
                    break;
                }
            }
        }
        out.push(Element {
            ai: ai.to_string(),
            value: after[..end].replace("\\(", "("),
        });
        rest = &after[end..];
    }
    Ok(out)
}

fn parse_unbracketed(s: &str) -> Result<Vec<Element>> {
    if !s.is_ascii() {
        return Err(Error::Syntax("barcode data must be ASCII".into()));
    }
    let mut rest = s;
    for sym in ["]C1", "]e0", "]d2", "]Q3", "]J1"] {
        if let Some(r) = rest.strip_prefix(sym) {
            rest = r;
            break;
        }
    }
    rest = rest.trim_start_matches(GS);
    let mut out = Vec::new();
    while !rest.is_empty() {
        let info = dict::ai_prefix(rest)
            .ok_or_else(|| Error::UnknownAi(rest.chars().take(4).collect()))?;
        let data = &rest[info.ai.len()..];
        let (value, tail) = match info.fixed_length().filter(|_| info.predefined_length) {
            Some(n) if data.len() >= n => data.split_at(n),
            Some(_) => (data, ""),
            None => match data.find(GS) {
                Some(i) => (&data[..i], &data[i + 1..]),
                None => (data, ""),
            },
        };
        out.push(Element {
            ai: info.ai.clone(),
            value: value.to_string(),
        });
        rest = tail.trim_start_matches(GS);
    }
    Ok(out)
}

/// Read `ai/value[/ai/value...]` starting at a primary key. `Ok(None)` when
/// the segments do not form a GS1 path, so the caller can try further right.
fn path_from(segs: &[&str]) -> Result<Option<Vec<Element>>> {
    if segs.len() < 2 || !segs.len().is_multiple_of(2) {
        return Ok(None);
    }
    let Some(key) = lookup(segs[0]) else {
        return Ok(None);
    };
    let Some(sequences) = &key.dl_primary_key else {
        return Ok(None);
    };
    let mut value = unpct(segs[1])?;
    if key.ai == "01" {
        value = gtin14(&value);
    }
    let mut out = vec![Element {
        ai: key.ai.clone(),
        value,
    }];
    let quals: Vec<&str> = segs[2..].iter().step_by(2).copied().collect();
    if !quals.is_empty() {
        let ordered = sequences.iter().any(|seq| {
            let mut pos = 0;
            quals
                .iter()
                .all(|q| match seq[pos..].iter().position(|s| s == q) {
                    Some(p) => {
                        pos += p + 1;
                        true
                    }
                    None => false,
                })
        });
        if !ordered {
            // Valid AIs in the wrong order is an error, not a path prefix.
            return if quals.iter().all(|q| lookup(q).is_some()) {
                Err(Error::DigitalLink(format!(
                    "key qualifiers {} are not allowed after ({}) in this order",
                    quals.iter().map(|q| format!("({q})")).collect::<String>(),
                    key.ai
                )))
            } else {
                Ok(None)
            };
        }
    }
    for pair in segs[2..].chunks(2) {
        out.push(Element {
            ai: pair[0].to_string(),
            value: unpct(pair[1])?,
        });
    }
    Ok(Some(out))
}

fn pct(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unpct(v: &str) -> Result<String> {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = v
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| Error::DigitalLink(format!("bad percent-encoding in {v:?}")))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| Error::DigitalLink(format!("{v:?} is not UTF-8")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_digits() {
        assert_eq!(check_digit("0952012345678"), Some('8'));
        assert_eq!(check_digit("0950600013435"), Some('2'));
        assert_eq!(check_digit("00614141123456789"), Some('0'));
        assert!(has_valid_check_digit("09520123456788"));
        assert!(!has_valid_check_digit("09520123456787"));
        assert_eq!(check_digit("12a"), None);
        assert_eq!(gtin14("9520123456788"), "09520123456788");
        assert_eq!(gtin14("96385074"), "00000096385074");
    }

    #[test]
    fn patterns() {
        assert!(matches_pattern("310n", "3103"));
        assert!(matches_pattern("35nn", "3542"));
        assert!(!matches_pattern("310n", "31033"));
        assert!(!matches_pattern("01", "02"));
    }

    #[test]
    fn percent_round_trip() {
        let v = "A/B%C&D=E?F#G'H";
        assert_eq!(pct(v), "A%2FB%25C%26D%3DE%3FF%23G%27H");
        assert_eq!(unpct(&pct(v)).unwrap(), v);
        assert!(unpct("%2").is_err());
    }

    #[test]
    fn pairings_across_symbols() {
        let a = Message::parse_unpaired("(02)10614141000415(37)40").unwrap();
        assert!(Message::parse("(02)10614141000415(37)40").is_err());
        let b = Message::parse_unpaired("(00)106141411234567897").unwrap();
        assert_eq!(Message::combine([&a, &b]).unwrap().elements().len(), 3);
        assert!(Message::combine([&a]).is_err());
        // Formats and check digits are still enforced.
        assert!(Message::parse_unpaired("(02)10614141000416(37)40").is_err());
    }
}
