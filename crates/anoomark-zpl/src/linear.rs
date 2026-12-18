// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Two-width linear symbologies: Code 39 (ISO/IEC 16388) and Interleaved
//! 2 of 5 (ISO/IEC 16390, the carrier of ITF-14 in GS1 General
//! Specifications §5.3).
//!
//! Both are described by narrow and wide elements only, so the encoders
//! return a run of [`Element`]s, starting with a bar and alternating bar and
//! space. The renderer turns them into dots with the `^BY` module width and
//! wide-to-narrow ratio.

use std::fmt;

/// One bar or space: narrow (one module) or wide (`ratio` modules).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    /// One module.
    Narrow,
    /// `ratio` modules (2.0 to 3.0 in ZPL `^BY`).
    Wide,
}

/// Why data cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinearError {
    /// The character has no encodation in the symbology.
    InvalidChar(char),
    /// Nothing to encode.
    Empty,
}

impl fmt::Display for LinearError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidChar(c) => write!(f, "character {c:?} cannot be encoded"),
            Self::Empty => f.write_str("no data"),
        }
    }
}

impl std::error::Error for LinearError {}

/// Code 39 character set in check-character value order (ISO/IEC 16388
/// Table 1): value 0–42.
const C39_CHARS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";

/// Nine-element patterns (5 bars, 4 spaces, 3 wide), first element in the
/// most significant of 9 bits, 1 = wide.
const C39_PATTERNS: [u16; 43] = [
    0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, 0x109, 0x049, 0x148,
    0x019, 0x118, 0x058, 0x00D, 0x10C, 0x04C, 0x01C, 0x103, 0x043, 0x142, 0x013, 0x112, 0x052,
    0x007, 0x106, 0x046, 0x016, 0x181, 0x0C1, 0x1C0, 0x091, 0x190, 0x0D0, 0x085, 0x184, 0x0C4,
    0x0A8, 0x0A2, 0x08A, 0x02A,
];
/// The start/stop character `*`.
const C39_STAR: u16 = 0x094;

fn push9(out: &mut Vec<Element>, pattern: u16) {
    for i in (0..9).rev() {
        out.push(if pattern >> i & 1 == 1 {
            Element::Wide
        } else {
            Element::Narrow
        });
    }
}

/// A Code 39 symbol: the elements (with start/stop and narrow
/// inter-character gaps) and the human-readable text, `*`-framed as ZPL
/// prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// Bar/space sequence, starting with a bar.
    pub elements: Vec<Element>,
    /// Interpretation line text.
    pub text: String,
}

/// Encode `data` as Code 39, adding the optional modulo 43 check
/// character (ZPL `^B3` parameter `e=Y`).
///
/// Lower-case letters are not part of Code 39 and are rejected, as are
/// other characters outside the 43-character set (full-ASCII Code 39 is
/// not produced by `^B3`).
pub fn code39(data: &str, check: bool) -> Result<Symbol, LinearError> {
    if data.is_empty() {
        return Err(LinearError::Empty);
    }
    let mut values = Vec::with_capacity(data.len() + 1);
    for c in data.chars() {
        let v = C39_CHARS.find(c).ok_or(LinearError::InvalidChar(c))?;
        values.push(v);
    }
    let mut text: String = data.to_string();
    if check {
        let sum: usize = values.iter().sum();
        let v = sum % 43;
        values.push(v);
        text.push(C39_CHARS.as_bytes()[v] as char);
    }
    let mut elements = Vec::with_capacity((values.len() + 2) * 10);
    push9(&mut elements, C39_STAR);
    for v in values {
        elements.push(Element::Narrow); // inter-character gap
        push9(&mut elements, C39_PATTERNS[v]);
    }
    elements.push(Element::Narrow);
    push9(&mut elements, C39_STAR);
    Ok(Symbol {
        elements,
        text: format!("*{text}*"),
    })
}

/// Interleaved 2 of 5 digit patterns: five elements, two wide, 1 = wide,
/// first element in the most significant of 5 bits.
const ITF_PATTERNS: [u8; 10] = [
    0b00110, 0b10001, 0b01001, 0b11000, 0b00101, 0b10100, 0b01100, 0b00011, 0b10010, 0b01010,
];

/// GS1 modulo 10 check digit (weights 3,1,3,… from the right), as used by
/// ITF-14 and by ZPL `^B2` with `e=Y`.
pub fn mod10(digits: &[u8]) -> u8 {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| u32::from(*d) * if i % 2 == 0 { 3 } else { 1 })
        .sum();
    ((10 - sum % 10) % 10) as u8
}

/// Encode digits as Interleaved 2 of 5, optionally appending a modulo 10
/// check digit. An odd number of digits gets a leading zero, as ZPL does.
pub fn itf(data: &str, check: bool) -> Result<Symbol, LinearError> {
    let mut digits = Vec::with_capacity(data.len() + 2);
    for c in data.chars() {
        let d = c.to_digit(10).ok_or(LinearError::InvalidChar(c))?;
        digits.push(d as u8);
    }
    if digits.is_empty() {
        return Err(LinearError::Empty);
    }
    if check {
        let c = mod10(&digits);
        digits.push(c);
    }
    if digits.len() % 2 == 1 {
        digits.insert(0, 0);
    }
    use Element::{Narrow as N, Wide as W};
    let mut elements = vec![N, N, N, N];
    for pair in digits.chunks(2) {
        let (a, b) = (
            ITF_PATTERNS[pair[0] as usize],
            ITF_PATTERNS[pair[1] as usize],
        );
        for i in (0..5).rev() {
            elements.push(if a >> i & 1 == 1 { W } else { N });
            elements.push(if b >> i & 1 == 1 { W } else { N });
        }
    }
    elements.extend([W, N, N]);
    Ok(Symbol {
        elements,
        text: digits.iter().map(|d| char::from(b'0' + d)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths(s: &Symbol) -> String {
        s.elements
            .iter()
            .map(|e| if *e == Element::Wide { 'w' } else { 'n' })
            .collect()
    }

    #[test]
    fn code39_frames_and_checks() {
        let s = code39("A1", true).unwrap();
        // start + gap + A + gap + 1 + gap + check + gap + stop
        assert_eq!(s.elements.len(), 9 * 5 + 4);
        // A = 10, 1 = 1, check = 11 = 'B'.
        assert_eq!(s.text, "*A1B*");
        assert_eq!(&widths(&s)[..9], "nwnnwnwnn");
        assert!(matches!(
            code39("ab", false),
            Err(LinearError::InvalidChar('a'))
        ));
    }

    #[test]
    fn itf_pads_and_checks() {
        // A published EAN-13, 4006381333931: check digit 1.
        let digits: Vec<u8> = "400638133393".bytes().map(|b| b - b'0').collect();
        assert_eq!(mod10(&digits), 1);
        let s = itf("1061414100001", true).unwrap();
        assert_eq!(s.text, "10614141000019");
        assert_eq!(s.elements.len(), 4 + 7 * 10 + 3);
        assert_eq!(itf("123", false).unwrap().text, "0123");
        assert!(itf("12a", false).is_err());
    }
}
