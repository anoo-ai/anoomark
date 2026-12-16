// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Code 128 encoder (ISO/IEC 15417), producing bar/space module widths.
//!
//! Uses code set B for text and switches to code set C for digit runs,
//! which is what keeps serial numbers and GTINs compact.

/// Element widths (bar, space, bar, space, bar, space) for symbol values
/// 0..=105, from the public symbology specification. Index 106 is STOP.
const PATTERNS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212",
    "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221",
    "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221",
    "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321",
    "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131",
    "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131",
    "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111",
    "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114",
    "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242",
    "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311",
    "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

const START_B: u8 = 104;
const START_C: u8 = 105;
const CODE_B: u8 = 100;
const CODE_C: u8 = 99;
const STOP: usize = 106;

/// Why a value cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// Empty input.
    Empty,
    /// A character outside printable ASCII (32..=126) was found.
    Unsupported(char),
}

fn digit_run(b: &[u8]) -> usize {
    b.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// Encode `data` into symbol values, including start and check, excluding stop.
pub fn encode_values(data: &str) -> Result<Vec<u8>, EncodeError> {
    if data.is_empty() {
        return Err(EncodeError::Empty);
    }
    if let Some(c) = data.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(EncodeError::Unsupported(c));
    }
    let b = data.as_bytes();
    let mut vals = Vec::with_capacity(b.len() + 4);
    let lead = digit_run(b);
    let mut in_c = lead >= 4 && (lead == b.len() || lead.is_multiple_of(2));
    vals.push(if in_c { START_C } else { START_B });

    let mut i = 0;
    while i < b.len() {
        if in_c {
            if digit_run(&b[i..]) >= 2 {
                vals.push((b[i] - b'0') * 10 + (b[i + 1] - b'0'));
                i += 2;
            } else {
                vals.push(CODE_B);
                in_c = false;
            }
        } else {
            let run = digit_run(&b[i..]);
            // Switching costs one symbol; it pays off for runs of 6+
            // (or 4+ that finish the data).
            if (run >= 6 || (run >= 4 && i + run == b.len())) && run.is_multiple_of(2) {
                vals.push(CODE_C);
                in_c = true;
            } else {
                vals.push(b[i] - 32);
                i += 1;
            }
        }
    }
    let check = vals
        .iter()
        .enumerate()
        .map(|(pos, &v)| u32::from(v) * (pos.max(1) as u32))
        .sum::<u32>()
        % 103;
    vals.push(check as u8);
    Ok(vals)
}

/// Encode `data` into alternating bar/space widths in modules, starting with
/// a bar and including the stop pattern. Quiet zones are not included.
pub fn encode(data: &str) -> Result<Vec<u8>, EncodeError> {
    let vals = encode_values(data)?;
    let mut widths = Vec::with_capacity(vals.len() * 6 + 7);
    for v in vals
        .iter()
        .map(|&v| usize::from(v))
        .chain(std::iter::once(STOP))
    {
        widths.extend(PATTERNS[v].bytes().map(|b| b - b'0'));
    }
    Ok(widths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_well_formed() {
        for (i, p) in PATTERNS.iter().enumerate() {
            let sum: u32 = p.bytes().map(|b| u32::from(b - b'0')).sum();
            assert_eq!(sum, if i == STOP { 13 } else { 11 }, "pattern {i}");
        }
    }

    #[test]
    fn check_digit_set_b() {
        // Start B (104), then P J J 1 2 3 C = 48 42 42 17 18 19 35.
        // Check = (104 + 48*1 + 42*2 + 42*3 + 17*4 + 18*5 + 19*6 + 35*7) mod 103 = 55.
        let v = encode_values("PJJ123C").unwrap();
        assert_eq!(v, vec![START_B, 48, 42, 42, 17, 18, 19, 35, 55]);
    }

    #[test]
    fn digits_use_set_c() {
        let v = encode_values("12345678").unwrap();
        assert_eq!(
            v,
            vec![
                START_C,
                12,
                34,
                56,
                78,
                ((105u32 + 12 + 34 * 2 + 56 * 3 + 78 * 4) % 103) as u8
            ]
        );
    }

    #[test]
    fn mixed_switches() {
        let v = encode_values("SN-00012345").unwrap();
        assert!(v.contains(&CODE_C));
        let widths = encode("SN-00012345").unwrap();
        assert_eq!(widths.len() % 6, 1); // n symbols * 6 + 7-element stop
    }

    #[test]
    fn rejects_control_chars() {
        assert_eq!(encode("a\tb"), Err(EncodeError::Unsupported('\t')));
    }
}
