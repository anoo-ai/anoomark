// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
// Drafted by Google Gemini 3.8 Flash (via Antigravity CLI), reviewed and tested by the maintainers;
// see docs/ai-provenance.md.

//! Implementation of EAN/UPC barcode symbologies according to ISO/IEC 15420
//! and the GS1 General Specifications.
//!
//! This module provides encoding routines and check digit calculation for:
//! - **EAN-13** (95 modules, 12 or 13 input digits)
//! - **UPC-A** (95 modules, 11 or 12 input digits)
//! - **EAN-8** (67 modules, 7 or 8 input digits)

/// An encoded EAN/UPC symbol, quiet zones excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// One entry per module, left to right: `true` = bar (1), `false` = space (0).
    pub modules: Vec<bool>,
    /// Same length as [`modules`](Symbol::modules): `true` where the module belongs
    /// to a guard pattern (start, centre, end), which printers draw taller than data bars.
    pub guard: Vec<bool>,
    /// All digits encoded, including the check digit (for UPC-A: 12 digits, not the implied leading 0).
    pub digits: String,
}

/// Errors that can occur when encoding or validating EAN/UPC barcodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EanError {
    /// The input length is invalid for the specified symbology.
    InvalidLength(usize),
    /// The input contains a non-ASCII-digit character.
    NonDigit(char),
    /// The provided check digit does not match the calculated check digit.
    BadCheckDigit {
        /// Expected check digit supplied in the input string.
        expected: u8,
        /// Actual check digit calculated from the data digits.
        calculated: u8,
    },
}

impl std::fmt::Display for EanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLength(len) => write!(f, "invalid input length: {len}"),
            Self::NonDigit(c) => write!(f, "invalid non-digit character: {c:?}"),
            Self::BadCheckDigit {
                expected,
                calculated,
            } => {
                write!(
                    f,
                    "bad check digit: expected {expected}, calculated {calculated}"
                )
            }
        }
    }
}

impl std::error::Error for EanError {}

/// Left-hand odd parity (L-code) patterns for digits 0–9.
/// Each character consists of 7 modules (2 bars and 2 spaces), starting with a space (0) and ending with a bar (1).
const L_PATTERNS: [[bool; 7]; 10] = [
    [false, false, false, true, true, false, true], // 0: 0001101
    [false, false, true, true, false, false, true], // 1: 0011001
    [false, false, true, false, false, true, true], // 2: 0010011
    [false, true, true, true, true, false, true],   // 3: 0111101
    [false, true, false, false, false, true, true], // 4: 0100011
    [false, true, true, false, false, false, true], // 5: 0110001
    [false, true, false, true, true, true, true],   // 6: 0101111
    [false, true, true, true, false, true, true],   // 7: 0111011
    [false, true, true, false, true, true, true],   // 8: 0110111
    [false, false, false, true, false, true, true], // 9: 0001011
];

/// Left-hand even parity (G-code) patterns for digits 0–9.
/// Each character consists of 7 modules, starting with a space (0) and ending with a bar (1).
const G_PATTERNS: [[bool; 7]; 10] = [
    [false, true, false, false, true, true, true], // 0: 0100111
    [false, true, true, false, false, true, true], // 1: 0110011
    [false, false, true, true, false, true, true], // 2: 0011011
    [false, true, false, false, false, false, true], // 3: 0100001
    [false, false, true, true, true, false, true], // 4: 0011101
    [false, true, true, true, false, false, true], // 5: 0111001
    [false, false, false, false, true, false, true], // 6: 0000101
    [false, false, true, false, false, false, true], // 7: 0010001
    [false, false, false, true, false, false, true], // 8: 0001001
    [false, false, true, false, true, true, true], // 9: 0010111
];

/// Right-hand even parity (R-code) patterns for digits 0–9.
/// Each character consists of 7 modules, starting with a bar (1) and ending with a space (0).
const R_PATTERNS: [[bool; 7]; 10] = [
    [true, true, true, false, false, true, false], // 0: 1110010
    [true, true, false, false, true, true, false], // 1: 1100110
    [true, true, false, true, true, false, false], // 2: 1101100
    [true, false, false, false, false, true, false], // 3: 1000010
    [true, false, true, true, true, false, false], // 4: 1011100
    [true, false, false, true, true, true, false], // 5: 1001110
    [true, false, true, false, false, false, false], // 6: 1010000
    [true, false, false, false, true, false, false], // 7: 1000100
    [true, false, false, true, false, false, false], // 8: 1001000
    [true, true, true, false, true, false, false], // 9: 1110100
];

/// EAN-13 parity encodation table for the first 6 data digits (digits 2 to 7)
/// determined by the leading first digit (0–9), according to ISO/IEC 15420 Table 2.
/// `false` indicates L-code, `true` indicates G-code.
const EAN13_PARITY: [[bool; 6]; 10] = [
    [false, false, false, false, false, false], // 0: L L L L L L
    [false, false, true, false, true, true],    // 1: L L G L G G
    [false, false, true, true, false, true],    // 2: L L G G L G
    [false, false, true, true, true, false],    // 3: L L G G G L
    [false, true, false, false, true, true],    // 4: L G L L G G
    [false, true, true, false, false, true],    // 5: L G G L L G
    [false, true, true, true, false, false],    // 6: L G G G L L
    [false, true, false, true, false, true],    // 7: L G L G L G
    [false, true, false, true, true, false],    // 8: L G L G G L
    [false, true, true, false, true, false],    // 9: L G G L G L
];

/// Start guard pattern: `101` (bar, space, bar).
const START_GUARD: [bool; 3] = [true, false, true];

/// Centre guard pattern: `01010` (space, bar, space, bar, space).
const CENTRE_GUARD: [bool; 5] = [false, true, false, true, false];

/// End guard pattern: `101` (bar, space, bar).
const END_GUARD: [bool; 3] = [true, false, true];

/// Appends modules from a slice along with their guard flags.
fn append_pattern(
    modules: &mut Vec<bool>,
    guards: &mut Vec<bool>,
    pattern: &[bool],
    is_guard: bool,
) {
    modules.extend_from_slice(pattern);
    guards.resize(guards.len() + pattern.len(), is_guard);
}

/// Computes the GS1 Modulo 10 check digit for an ASCII numeric payload.
///
/// Weights alternate 3 and 1 from right to left, with the rightmost data digit
/// (immediately preceding the check digit position) assigned weight 3.
/// Returns `None` if `body` is empty or contains non-digit characters.
#[must_use]
pub fn check_digit(body: &str) -> Option<u8> {
    if body.is_empty() {
        return None;
    }

    let mut sum: u32 = 0;
    let mut weight: u32 = 3;

    for byte in body.as_bytes().iter().rev() {
        if !byte.is_ascii_digit() {
            return None;
        }
        let digit = u32::from(byte - b'0');
        sum += digit * weight;
        weight = 4 - weight; // alternates between 3 and 1
    }

    let rem = sum % 10;
    let check = if rem == 0 { 0 } else { 10 - rem };
    Some(check as u8)
}

/// Validates or computes the check digit for an input string of expected lengths.
fn process_input(data: &str, short_len: usize, full_len: usize) -> Result<String, EanError> {
    let len = data.len();
    if len != short_len && len != full_len {
        return Err(EanError::InvalidLength(len));
    }

    for c in data.chars() {
        if !c.is_ascii_digit() {
            return Err(EanError::NonDigit(c));
        }
    }

    if len == short_len {
        let cd = check_digit(data).expect("already validated non-empty and all digits");
        let mut full = String::with_capacity(full_len);
        full.push_str(data);
        full.push((b'0' + cd) as char);
        Ok(full)
    } else {
        let (body, cd_str) = data.split_at(short_len);
        let expected = cd_str.as_bytes()[0] - b'0';
        let calculated = check_digit(body).expect("already validated non-empty and all digits");
        if expected != calculated {
            return Err(EanError::BadCheckDigit {
                expected,
                calculated,
            });
        }
        Ok(data.to_string())
    }
}

/// Encodes a 13-digit EAN-13 string into symbol modules and guard markers (95 modules).
fn encode_ean13_digits(digits13: &str) -> (Vec<bool>, Vec<bool>) {
    let bytes = digits13.as_bytes();
    let first = (bytes[0] - b'0') as usize;
    let parity = EAN13_PARITY[first];

    let mut modules = Vec::with_capacity(95);
    let mut guard = Vec::with_capacity(95);

    // Start guard (3 modules)
    append_pattern(&mut modules, &mut guard, &START_GUARD, true);

    // Left half: 6 digits (modules 3..45)
    for (i, &is_g) in parity.iter().enumerate() {
        let digit = (bytes[i + 1] - b'0') as usize;
        let pattern = if is_g {
            &G_PATTERNS[digit]
        } else {
            &L_PATTERNS[digit]
        };
        append_pattern(&mut modules, &mut guard, pattern, false);
    }

    // Centre guard (5 modules, modules 45..50)
    append_pattern(&mut modules, &mut guard, &CENTRE_GUARD, true);

    // Right half: 6 digits encoded with R-code (modules 50..92)
    for &byte in &bytes[7..13] {
        let digit = (byte - b'0') as usize;
        append_pattern(&mut modules, &mut guard, &R_PATTERNS[digit], false);
    }

    // End guard (3 modules, modules 92..95)
    append_pattern(&mut modules, &mut guard, &END_GUARD, true);

    (modules, guard)
}

/// EAN-13 from 12 digits (check digit computed) or 13 digits (check digit verified).
///
/// Produces a symbol of 95 modules.
pub fn ean13(data: &str) -> Result<Symbol, EanError> {
    let digits = process_input(data, 12, 13)?;
    let (modules, guard) = encode_ean13_digits(&digits);
    Ok(Symbol {
        modules,
        guard,
        digits,
    })
}

/// UPC-A from 11 or 12 digits; encoded exactly as EAN-13 with a leading 0.
///
/// Produces a symbol of 95 modules; [`Symbol::digits`] retains the 12 UPC-A digits.
pub fn upc_a(data: &str) -> Result<Symbol, EanError> {
    let digits = process_input(data, 11, 12)?;
    let mut ean13_equivalent = String::with_capacity(13);
    ean13_equivalent.push('0');
    ean13_equivalent.push_str(&digits);

    let (modules, guard) = encode_ean13_digits(&ean13_equivalent);
    Ok(Symbol {
        modules,
        guard,
        digits,
    })
}

/// EAN-8 from 7 digits (check digit computed) or 8 digits (check digit verified).
///
/// Produces a symbol of 67 modules.
pub fn ean8(data: &str) -> Result<Symbol, EanError> {
    let digits = process_input(data, 7, 8)?;
    let bytes = digits.as_bytes();

    let mut modules = Vec::with_capacity(67);
    let mut guard = Vec::with_capacity(67);

    // Start guard (3 modules)
    append_pattern(&mut modules, &mut guard, &START_GUARD, true);

    // Left half: 4 digits encoded using L-code (modules 3..31)
    for &byte in &bytes[0..4] {
        let digit = (byte - b'0') as usize;
        append_pattern(&mut modules, &mut guard, &L_PATTERNS[digit], false);
    }

    // Centre guard (5 modules, modules 31..36)
    append_pattern(&mut modules, &mut guard, &CENTRE_GUARD, true);

    // Right half: 4 digits encoded using R-code (modules 36..64)
    for &byte in &bytes[4..8] {
        let digit = (byte - b'0') as usize;
        append_pattern(&mut modules, &mut guard, &R_PATTERNS[digit], false);
    }

    // End guard (3 modules, modules 64..67)
    append_pattern(&mut modules, &mut guard, &END_GUARD, true);

    Ok(Symbol {
        modules,
        guard,
        digits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_digit_calculation() {
        // Standard check digit test from prompt: 400638133393 -> 1
        assert_eq!(check_digit("400638133393"), Some(1));

        // UPC-A payload check digit
        assert_eq!(check_digit("03600029145"), Some(2));

        // EAN-8 payload check digit: 9638507 -> 4
        assert_eq!(check_digit("9638507"), Some(4));

        // Non-digit and empty inputs
        assert_eq!(check_digit(""), None);
        assert_eq!(check_digit("40063813339A"), None);
        assert_eq!(check_digit("40063 813339"), None);
    }

    #[test]
    fn test_ean13_encoding_and_module_count() {
        let sym_computed = ean13("400638133393").expect("should compute check digit");
        assert_eq!(sym_computed.digits, "4006381333931");
        assert_eq!(sym_computed.modules.len(), 95);
        assert_eq!(sym_computed.guard.len(), 95);

        let sym_verified = ean13("4006381333931").expect("should verify check digit");
        assert_eq!(sym_computed, sym_verified);
    }

    #[test]
    fn test_upc_a_matches_ean13_leading_zero() {
        let upc = upc_a("03600029145").expect("UPC-A encoding should succeed");
        assert_eq!(upc.digits, "036000291452");
        assert_eq!(upc.modules.len(), 95);

        let ean = ean13("003600029145").expect("EAN-13 encoding should succeed");
        assert_eq!(ean.digits, "0036000291452");
        assert_eq!(ean.modules.len(), 95);

        // Modules and guards must be completely identical
        assert_eq!(upc.modules, ean.modules);
        assert_eq!(upc.guard, ean.guard);
    }

    #[test]
    fn test_ean8_encoding_and_module_count() {
        let sym = ean8("9638507").expect("should encode 7-digit EAN-8");
        assert_eq!(sym.digits, "96385074");
        assert_eq!(sym.modules.len(), 67);
        assert_eq!(sym.guard.len(), 67);

        let sym_verified = ean8("96385074").expect("should encode 8-digit EAN-8");
        assert_eq!(sym, sym_verified);
    }

    #[test]
    fn test_guard_positions_ean13() {
        let sym = ean13("4006381333931").unwrap();

        // Start guard: modules 0..3 (101)
        assert_eq!(&sym.modules[0..3], &[true, false, true]);
        assert!(sym.guard[0..3].iter().all(|&g| g));

        // Left data bars: modules 3..45 (not guard)
        assert!(sym.guard[3..45].iter().all(|&g| !g));

        // Centre guard: modules 45..50 (01010)
        assert_eq!(&sym.modules[45..50], &[false, true, false, true, false]);
        assert!(sym.guard[45..50].iter().all(|&g| g));

        // Right data bars: modules 50..92 (not guard)
        assert!(sym.guard[50..92].iter().all(|&g| !g));

        // End guard: modules 92..95 (101)
        assert_eq!(&sym.modules[92..95], &[true, false, true]);
        assert!(sym.guard[92..95].iter().all(|&g| g));
    }

    #[test]
    fn test_guard_positions_ean8() {
        let sym = ean8("96385074").unwrap();

        // Start guard: modules 0..3 (101)
        assert_eq!(&sym.modules[0..3], &[true, false, true]);
        assert!(sym.guard[0..3].iter().all(|&g| g));

        // Left data bars: modules 3..31 (4 digits * 7 modules = 28)
        assert!(sym.guard[3..31].iter().all(|&g| !g));

        // Centre guard: modules 31..36 (01010)
        assert_eq!(&sym.modules[31..36], &[false, true, false, true, false]);
        assert!(sym.guard[31..36].iter().all(|&g| g));

        // Right data bars: modules 36..64 (4 digits * 7 modules = 28)
        assert!(sym.guard[36..64].iter().all(|&g| !g));

        // End guard: modules 64..67 (101)
        assert_eq!(&sym.modules[64..67], &[true, false, true]);
        assert!(sym.guard[64..67].iter().all(|&g| g));
    }

    #[test]
    fn test_error_handling() {
        // Invalid lengths
        assert_eq!(ean13("123"), Err(EanError::InvalidLength(3)));
        assert_eq!(upc_a("1234567890"), Err(EanError::InvalidLength(10)));
        assert_eq!(ean8("123456"), Err(EanError::InvalidLength(6)));

        // Non-digit characters
        assert_eq!(ean13("40063813339X"), Err(EanError::NonDigit('X')));
        assert_eq!(upc_a("0360002914A"), Err(EanError::NonDigit('A')));
        assert_eq!(ean8("963850-"), Err(EanError::NonDigit('-')));

        // Bad check digits
        assert_eq!(
            ean13("4006381333939"),
            Err(EanError::BadCheckDigit {
                expected: 9,
                calculated: 1,
            })
        );
        assert_eq!(
            upc_a("036000291458"),
            Err(EanError::BadCheckDigit {
                expected: 8,
                calculated: 2,
            })
        );
        assert_eq!(
            ean8("96385070"),
            Err(EanError::BadCheckDigit {
                expected: 0,
                calculated: 4,
            })
        );
    }
}

/// Independent checks written by the maintainers (not by the drafting model).
#[cfg(test)]
mod maintainer_tests {
    use super::*;
    // Decode modules back to digits with independently written tables.
    const L: [&str; 10] = [
        "0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011",
        "0110111", "0001011",
    ];
    fn inv(s: &str) -> String {
        s.chars()
            .map(|c| if c == '0' { '1' } else { '0' })
            .collect()
    }
    fn digit(bits: &str) -> (char, char) {
        for (d, l) in L.iter().enumerate() {
            let g: String = inv(l).chars().rev().collect();
            if bits == *l {
                return (char::from(b'0' + d as u8), 'L');
            }
            if bits == g {
                return (char::from(b'0' + d as u8), 'G');
            }
            if bits == inv(l) {
                return (char::from(b'0' + d as u8), 'R');
            }
        }
        panic!("bad {bits}")
    }
    fn s(m: &[bool]) -> String {
        m.iter().map(|&b| if b { '1' } else { '0' }).collect()
    }
    #[test]
    fn decode13() {
        let sym = ean13("400638133393").unwrap();
        assert_eq!(sym.digits, "4006381333931");
        let m = s(&sym.modules);
        assert_eq!(m.len(), 95);
        assert_eq!(&m[0..3], "101");
        assert_eq!(&m[45..50], "01010");
        assert_eq!(&m[92..95], "101");
        let mut par = String::new();
        let mut ds = String::new();
        for i in 0..6 {
            let (d, p) = digit(&m[3 + 7 * i..10 + 7 * i]);
            ds.push(d);
            par.push(p);
        }
        for i in 0..6 {
            let (d, p) = digit(&m[50 + 7 * i..57 + 7 * i]);
            ds.push(d);
            assert_eq!(p, 'R');
        }
        assert_eq!(ds, "006381333931");
        assert_eq!(par, "LGLLGG"); // first digit 4
        assert_eq!(sym.guard.iter().filter(|g| **g).count(), 11);
        assert!(ean13("4006381333932").is_err());
        assert!(ean13("40063813339").is_err());
        assert!(ean13("40063813339a").is_err());
    }
    #[test]
    fn upc_and_8() {
        assert_eq!(
            upc_a("03600029145").unwrap().modules,
            ean13("003600029145").unwrap().modules
        );
        assert_eq!(upc_a("03600029145").unwrap().digits, "036000291452");
        let e8 = ean8("9638507").unwrap();
        assert_eq!(e8.digits, "96385074");
        assert_eq!(e8.modules.len(), 67);
        let m = s(&e8.modules);
        let mut ds = String::new();
        for i in 0..4 {
            let (d, p) = digit(&m[3 + 7 * i..10 + 7 * i]);
            assert_eq!(p, 'L');
            ds.push(d);
        }
        for i in 0..4 {
            let (d, p) = digit(&m[36 + 7 * i..43 + 7 * i]);
            assert_eq!(p, 'R');
            ds.push(d);
        }
        assert_eq!(ds, "96385074");
    }
}
