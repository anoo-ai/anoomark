// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! The GS1 Barcode Syntax Dictionary, parsed once at first use.
//!
//! The dictionary file is published by GS1 AISBL under the Apache License 2.0
//! and is shipped unmodified in `data/`, with its own copyright notice.

use std::collections::BTreeMap;
use std::sync::OnceLock;

const DICTIONARY: &str = include_str!("../data/gs1-syntax-dictionary.txt");

/// Character set of one component of an AI's data field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    /// Digits 0-9.
    Numeric,
    /// GS1 AI encodable character set 82.
    Cset82,
    /// GS1 AI encodable character set 39.
    Cset39,
    /// URL-safe base64 (`A-Z a-z 0-9 - _ =`).
    Base64Url,
}

impl Charset {
    /// Whether `c` belongs to this character set.
    pub fn contains(self, c: char) -> bool {
        match self {
            Charset::Numeric => c.is_ascii_digit(),
            Charset::Cset82 => c.is_ascii_alphanumeric() || "!\"%&'()*+,-./:;<=>?_".contains(c),
            Charset::Cset39 => c.is_ascii_digit() || c.is_ascii_uppercase() || "#-/".contains(c),
            Charset::Base64Url => c.is_ascii_alphanumeric() || "-_=".contains(c),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Charset::Numeric => "digits",
            Charset::Cset82 => "GS1 character set 82",
            Charset::Cset39 => "GS1 character set 39",
            Charset::Base64Url => "URL-safe base64",
        }
    }
}

/// One component of an AI's data field, such as `N13,csum` or `[X..17]`.
#[derive(Debug, Clone)]
pub struct Component {
    /// Allowed characters.
    pub charset: Charset,
    /// Minimum length.
    pub min: usize,
    /// Maximum length.
    pub max: usize,
    /// Whether the component may be left out.
    pub optional: bool,
    /// Names of the content checks ("linters") the dictionary assigns.
    pub linters: Vec<String>,
}

/// Dictionary entry for one Application Identifier.
#[derive(Debug, Clone)]
pub struct AiInfo {
    /// The AI, e.g. `"01"` or `"3103"`.
    pub ai: String,
    /// Short title, e.g. `"GTIN"`.
    pub title: String,
    /// Pre-defined length: never needs an FNC1 separator after it.
    pub predefined_length: bool,
    /// May appear as a GS1 Digital Link data attribute (query parameter).
    pub dl_attribute: bool,
    /// The data field, component by component.
    pub components: Vec<Component>,
    /// When this AI is a Digital Link primary key: the allowed qualifier
    /// sequences (each in path order). `Some(vec![])` = key without qualifiers.
    pub dl_primary_key: Option<Vec<Vec<String>>>,
    /// `req=` groups: at least one alternative must be fully present.
    pub requires: Vec<Vec<Vec<String>>>,
    /// `ex=` patterns that must not appear with this AI.
    pub excludes: Vec<String>,
}

impl AiInfo {
    /// Total data length when it is fixed (no optional or variable parts).
    pub fn fixed_length(&self) -> Option<usize> {
        self.components.iter().try_fold(0, |n, c| {
            (c.min == c.max && !c.optional).then_some(n + c.max)
        })
    }

    /// Longest allowed data length.
    pub fn max_length(&self) -> usize {
        self.components.iter().map(|c| c.max).sum()
    }

    pub(crate) fn describe_charsets(&self) -> String {
        let mut names: Vec<_> = self.components.iter().map(|c| c.charset.name()).collect();
        names.dedup();
        names.join(" then ")
    }
}

/// Look up an Application Identifier, e.g. `lookup("01")`.
pub fn lookup(ai: &str) -> Option<&'static AiInfo> {
    table().get(ai)
}

/// Every AI in the dictionary, in lexical order.
pub fn all() -> impl Iterator<Item = &'static AiInfo> {
    table().values()
}

/// The AI at the start of `s`, if any. GS1 AIs are prefix-free, so at most
/// one of the 2, 3 or 4 digit prefixes can match.
pub(crate) fn ai_prefix(s: &str) -> Option<&'static AiInfo> {
    (2..=4).filter_map(|n| s.get(..n)).find_map(lookup)
}

fn table() -> &'static BTreeMap<String, AiInfo> {
    static TABLE: OnceLock<BTreeMap<String, AiInfo>> = OnceLock::new();
    TABLE.get_or_init(|| parse(DICTIONARY))
}

fn parse(text: &str) -> BTreeMap<String, AiInfo> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let (body, title) = match line.split_once('#') {
            Some((b, t)) => (b, t.trim()),
            None => (line, ""),
        };
        let mut tokens = body.split_whitespace().peekable();
        let Some(ais) = tokens.next() else { continue };
        let mut flags = "";
        if let Some(t) = tokens.peek() {
            if !t.starts_with(['N', 'X', 'Y', 'Z', '[']) {
                flags = tokens.next().unwrap_or_default();
            }
        }
        let mut components = Vec::new();
        let mut info = AiInfo {
            ai: String::new(),
            title: title.to_string(),
            predefined_length: flags.contains('*'),
            dl_attribute: flags.contains('?'),
            components: Vec::new(),
            dl_primary_key: None,
            requires: Vec::new(),
            excludes: Vec::new(),
        };
        for t in tokens {
            if let Some(c) = parse_component(t) {
                components.push(c);
            } else if t == "dlpkey" {
                info.dl_primary_key = Some(Vec::new());
            } else if let Some(v) = t.strip_prefix("dlpkey=") {
                info.dl_primary_key = Some(
                    v.split('|')
                        .map(|seq| seq.split(',').map(str::to_string).collect())
                        .collect(),
                );
            } else if let Some(v) = t.strip_prefix("req=") {
                info.requires.push(
                    v.split(',')
                        .map(|alt| alt.split('+').map(str::to_string).collect())
                        .collect(),
                );
            } else if let Some(v) = t.strip_prefix("ex=") {
                info.excludes.extend(v.split(',').map(str::to_string));
            }
        }
        info.components = components;
        for ai in expand(ais) {
            out.insert(ai.clone(), AiInfo { ai, ..info.clone() });
        }
    }
    out
}

fn expand(ais: &str) -> Vec<String> {
    match ais.split_once('-') {
        Some((a, b)) if a.len() == b.len() => match (a.parse::<u32>(), b.parse::<u32>()) {
            (Ok(lo), Ok(hi)) => (lo..=hi).map(|n| format!("{n:0w$}", w = a.len())).collect(),
            _ => Vec::new(),
        },
        Some(_) => Vec::new(),
        None if ais.chars().all(|c| c.is_ascii_digit()) => vec![ais.to_string()],
        None => Vec::new(),
    }
}

fn parse_component(t: &str) -> Option<Component> {
    let (t, optional) = match t.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        Some(inner) => (inner, true),
        None => (t, false),
    };
    let mut parts = t.split(',');
    let spec = parts.next()?;
    let charset = match spec.chars().next()? {
        'N' => Charset::Numeric,
        'X' => Charset::Cset82,
        'Y' => Charset::Cset39,
        'Z' => Charset::Base64Url,
        _ => return None,
    };
    let len = &spec[1..];
    let (min, max) = match len.split_once("..") {
        Some((lo, hi)) => (
            if lo.is_empty() { 1 } else { lo.parse().ok()? },
            hi.parse().ok()?,
        ),
        None => {
            let n = len.parse().ok()?;
            (n, n)
        }
    };
    Some(Component {
        charset,
        min,
        max,
        optional,
        linters: parts.map(str::to_string).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_entries() {
        let gtin = lookup("01").unwrap();
        assert_eq!(gtin.title, "GTIN");
        assert!(gtin.predefined_length && gtin.dl_attribute);
        assert_eq!(gtin.fixed_length(), Some(14));
        assert_eq!(
            gtin.dl_primary_key,
            Some(vec![
                vec!["22".to_string(), "10".into(), "21".into()],
                vec!["235".into()]
            ])
        );
        let serial = lookup("21").unwrap();
        assert!(!serial.predefined_length && !serial.dl_attribute);
        assert_eq!(serial.max_length(), 20);
        assert_eq!(lookup("3103").unwrap().title, "NET WEIGHT (kg)");
        assert!(lookup("3106").is_none());
        let grai = lookup("8003").unwrap();
        assert_eq!(grai.components.len(), 3);
        assert!(grai.components[2].optional);
        assert!(all().count() > 400);
    }

    #[test]
    fn prefix_lookup() {
        assert_eq!(ai_prefix("0109520123456788").unwrap().ai, "01");
        assert_eq!(ai_prefix("3103000195").unwrap().ai, "3103");
        assert_eq!(ai_prefix("8006").unwrap().ai, "8006");
        assert!(ai_prefix("9").is_none());
    }
}
